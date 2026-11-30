use std::{
    io::IsTerminal,
    net::{IpAddr, SocketAddr},
    path::PathBuf,
};

use anyhow::{Context, Result};
use clap::Parser;
use clapier::AppState;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

/// clapier - the Nabaztag:tag's HTTP burrow.
#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Listen address
    #[arg(long, default_value = "0.0.0.0:80")]
    bind: SocketAddr,

    /// Base content tree to serve behind the overlay (a tree containing
    /// vl/); optional since the overlay can carry everything
    #[arg(long)]
    root: Option<PathBuf>,

    /// Overlay tree tried before the root: rabbits/<mac>/… for requests
    /// carrying a valid `m` query param, then common/…
    #[arg(long)]
    overlay: Option<PathBuf>,

    /// Rabbit IP: its requests get a 🐰 tag in logs and on the status page
    #[arg(long)]
    rabbit: Option<IpAddr>,

    /// UDP port of the rabbits' broadcast log channel, listened to for
    /// the fleet table's pulses; 0 turns the listener off
    #[arg(long, default_value_t = 9999)]
    pulse_port: u16,

    /// Seconds between /status polls of the fleet's rabbits; 0 turns
    /// the poller off
    #[arg(long, default_value_t = 30)]
    poll_secs: u64,

    /// The garenne bytecode installed automatically for a rabbit whose
    /// burrow has no bc.jsp yet (the adoption); absent file at the
    /// default path just turns adoption off
    #[arg(long, default_value = "garenne.bin")]
    garenne: PathBuf,

    /// A lapin firmware (.sim or .bin) to keep among the overlay's
    /// images at start, for the web app's "Wake a rabbit" page and the
    /// rabbits' updates; an absent file at the default path is normal
    #[arg(long, default_value = "lapin.sim")]
    lapin: PathBuf,

    /// The address rabbits reach this clapier at, given to a new rabbit
    /// by the "Wake a rabbit" page: a dotted IPv4 or a name, and a port
    /// (192.168.1.10:8080, clapier.example.org). Unset, the page works
    /// it out from the address the browser used.
    #[arg(long, value_parser = clapier::wake::parse_advertise)]
    advertise: Option<String>,

    /// When a rabbit's line gets a key (docs/terrier.md): first-contact
    /// gives one to a rabbit that calls without one (right at home);
    /// claim leaves it to whoever proves the rabbit is theirs (a server
    /// on the internet); off keeps every line open
    #[arg(long, value_enum, default_value_t = Pairing::FirstContact)]
    pairing: Pairing,

    /// Rabbits' lines held at most; beyond, calls are asked to wait
    #[arg(long, default_value_t = 10_000)]
    max_lines: usize,

    /// clapier sits behind a reverse proxy: a line's caller is the
    /// proxy's last X-Forwarded-For address, for the per-address limits
    #[arg(long)]
    behind_proxy: bool,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Pairing {
    FirstContact,
    Claim,
    Off,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_ansi(std::io::stdout().is_terminal())
        .init();

    if args.root.is_none() && args.overlay.is_none() {
        anyhow::bail!("nothing to serve: pass --root, --overlay or both");
    }
    let root = args
        .root
        .map(|r| {
            r.canonicalize()
                .with_context(|| format!("content root not found: {}", r.display()))
        })
        .transpose()?;
    if let Some(root) = &root
        && !root.join("vl").is_dir()
    {
        warn!(
            "no vl/ under {} - the rabbit will not find bc.jsp there",
            root.display()
        );
    }

    // Fail fast on a bad overlay path: silently serving the base tree
    // when a deploy is believed active would be worse than not starting.
    let overlay = args
        .overlay
        .map(|o| {
            o.canonicalize()
                .with_context(|| format!("overlay not found: {}", o.display()))
        })
        .transpose()?;

    // Adoption is best-effort: the bin beside the binary (the release
    // archive layout) turns it on; a missing default path is normal.
    let garenne = match args.garenne.canonicalize() {
        Ok(bin) => {
            info!(
                "adoption on: {} serves as bc.jsp for new rabbits",
                bin.display()
            );
            Some(bin)
        }
        Err(_) => {
            info!(
                "adoption off: no garenne at {} (pass --garenne to enable)",
                args.garenne.display()
            );
            None
        }
    };

    // lapin beside the binary (the release archive layout) joins the
    // overlay's images, where the setup page and the updates find it.
    match (&overlay, args.lapin.is_file()) {
        (Some(overlay), true) => match clapier::wake::import_lapin(overlay, &args.lapin) {
            Ok(name) => info!("lapin: {} kept as {name}", args.lapin.display()),
            Err(e) => warn!("lapin: {} left aside: {e}", args.lapin.display()),
        },
        (None, true) => warn!(
            "lapin: {} left aside: no --overlay to keep it in",
            args.lapin.display()
        ),
        (_, false) => {}
    }

    let terrier = clapier::terrier::Terrier::new(
        clapier_terrier::Config {
            pairing: match args.pairing {
                Pairing::FirstContact => clapier_terrier::Pairing::FirstContact,
                Pairing::Claim => clapier_terrier::Pairing::Claim,
                Pairing::Off => clapier_terrier::Pairing::Off,
            },
            max_lines: args.max_lines,
            ..clapier_terrier::Config::default()
        },
        clapier::terrier::keyring(overlay.as_deref()),
        args.behind_proxy,
    );
    let app = AppState::with_terrier(
        root.clone(),
        overlay.clone(),
        args.rabbit,
        garenne,
        args.advertise,
        terrier,
    );
    tokio::spawn(clapier::terrier::follow(app.clone()));
    let hub = app.terrier.hub.clone();
    if args.pulse_port != 0 {
        tokio::spawn(clapier::listen_pulses(app.clone(), args.pulse_port));
    }
    if args.poll_secs != 0 {
        tokio::spawn(clapier::poll_statuses(
            app.clone(),
            std::time::Duration::from_secs(args.poll_secs),
        ));
    }
    let router = clapier::router(app);
    let listener = tokio::net::TcpListener::bind(args.bind)
        .await
        .with_context(|| format!("cannot bind {}", args.bind))?;
    match (&root, &overlay) {
        (Some(r), Some(o)) => info!(
            "clapier listening on http://{} - serving {} + overlay {}",
            args.bind,
            r.display(),
            o.display()
        ),
        (Some(r), None) => info!(
            "clapier listening on http://{} - serving {}",
            args.bind,
            r.display()
        ),
        (None, Some(o)) => info!(
            "clapier listening on http://{} - serving overlay {}",
            args.bind,
            o.display()
        ),
        (None, None) => unreachable!("rejected above"),
    }
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown_signal().await;
        // the rabbits are asked to call back spread over a minute
        hub.bye_all("clapier is restarting").await;
    })
    .await?;
    info!("clapier shut down");
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.ok();
    };
    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}
