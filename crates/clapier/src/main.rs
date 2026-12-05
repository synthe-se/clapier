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

    /// Rabbits' lines held at most (docs/line.md); beyond, calls are
    /// asked to wait
    #[arg(long, default_value_t = 10_000)]
    max_lines: usize,

    /// Also offer the rabbits' line over TLS on this address (TLS 1.3,
    /// a raw public key the rabbits pin; docs/line.md). Alone, on
    /// 0.0.0.0:4434, the port every rabbit that holds a pin calls
    #[arg(long, num_args = 0..=1, default_missing_value = "0.0.0.0:4434")]
    line_tls: Option<SocketAddr>,

    /// Where accounts, households and the audit trail are kept (private
    /// to this user); default: the overlay's `state/` folder
    #[arg(long, env = "CLAPIER_STATE")]
    state: Option<PathBuf>,

    /// Many households over the internet, behind an HTTPS proxy: needs
    /// --public-origin; passwords off, an address on every account and
    /// quotas by default; the first account asks the code printed at start
    #[arg(long, env = "CLAPIER_HOSTED")]
    hosted: bool,

    /// The address people open clapier at (https://clapier.example, or
    /// http://localhost:8080 on this machine): where passkeys work, and
    /// the origin of every link sent by mail
    #[arg(long, env = "CLAPIER_PUBLIC_ORIGIN")]
    public_origin: Option<String>,

    /// Passwords as a way in: on at home (a plain-HTTP clapier cannot
    /// have passkeys), off when hosted
    #[arg(long, value_enum)]
    passwords: Option<Toggle>,

    /// Who may open an account: anybody, or only through an invitation;
    /// open on a hosted clapier that sends mail, by invitation otherwise
    #[arg(long, value_enum)]
    registration: Option<clapier::Registration>,

    /// Whether every account gives an e-mail address (with mail set up):
    /// optional at home, required when hosted
    #[arg(long, value_enum)]
    email: Option<EmailRule>,

    /// What a household may keep (sounds and firmware images), in
    /// megabytes; 50 when hosted, no limit at home
    #[arg(long)]
    quota_mb: Option<u64>,

    /// The JMAP server mail is sent through (https://mail.example.org);
    /// unset, nothing that needs mail is offered
    #[arg(long, env = "CLAPIER_JMAP_URL")]
    jmap_url: Option<String>,

    /// The address mail is sent from: an identity of the JMAP account
    #[arg(long, env = "CLAPIER_JMAP_FROM")]
    jmap_from: Option<String>,

    /// A file holding the JMAP bearer token (a Stalwart API key); or
    /// the CLAPIER_JMAP_TOKEN environment variable
    #[arg(long)]
    jmap_token_file: Option<PathBuf>,

    /// The account name for Basic authentication (with an app password
    /// in --jmap-password-file or CLAPIER_JMAP_PASSWORD), instead of a token
    #[arg(long, env = "CLAPIER_JMAP_USER")]
    jmap_user: Option<String>,

    #[arg(long)]
    jmap_password_file: Option<PathBuf>,

    /// For someone locked out of their account: prints ten new recovery
    /// codes for LOGIN (the old ones stop working), then exits
    #[arg(long, value_name = "LOGIN")]
    recovery_codes_for: Option<String>,

    /// Writes a consistent copy of the accounts' database to PATH (which
    /// must not exist yet), while clapier runs or not, then exits
    #[arg(long, value_name = "PATH")]
    backup: Option<PathBuf>,

    /// Prints how the accounts' database is doing (its size, free pages,
    /// write-ahead log, settings, last maintenance), then exits
    #[arg(long)]
    db_status: bool,

    /// Where the weather comes from: Open-Meteo's forecast API (no key,
    /// free for non-commercial use, data CC BY 4.0), or `off`
    #[arg(long, env = "CLAPIER_WEATHER_URL", default_value = clapier::services::weather::FORECAST)]
    weather_url: String,

    /// Where places are found by name: Open-Meteo's geocoding API
    #[arg(long, env = "CLAPIER_GEOCODING_URL", default_value = clapier::services::weather::GEOCODING)]
    geocoding_url: String,

    /// Piper's command (piper-tts, or a built piper_exe): with --voices
    /// and lame, rabbits speak (the hour, the weather, what is typed)
    #[arg(long, env = "CLAPIER_PIPER")]
    piper: Option<PathBuf>,

    /// A folder with one Piper voice per language (fr*.onnx, en*.onnx,
    /// each with its .onnx.json)
    #[arg(long, env = "CLAPIER_VOICES")]
    voices: Option<PathBuf>,

    /// LAME's command, which makes what the voice says, and a voice message
    /// for a paired rabbit, an MP3 the rabbit plays (mono, 32 kHz, constant
    /// bitrate); without it, no voice, and partners send library sounds only
    #[arg(long, env = "CLAPIER_LAME", default_value = "lame")]
    lame: PathBuf,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Toggle {
    On,
    Off,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum EmailRule {
    Optional,
    Required,
}

/// A secret from a file (trimmed), else from the environment.
fn secret_from(file: Option<&PathBuf>, env: &str) -> Result<Option<String>> {
    if let Some(file) = file {
        let text = std::fs::read_to_string(file)
            .with_context(|| format!("cannot read {}", file.display()))?;
        return Ok(Some(text.trim().to_string()));
    }
    Ok(std::env::var(env).ok().filter(|v| !v.trim().is_empty()))
}

fn mailer(args: &Args) -> Result<Option<std::sync::Arc<dyn clapier::mail::Mailer>>> {
    let Some(url) = &args.jmap_url else {
        return Ok(None);
    };
    let from = args
        .jmap_from
        .clone()
        .context("--jmap-url needs --jmap-from, the address mail is sent from")?;
    let credentials = match &args.jmap_user {
        Some(user) => clapier::mail::Credentials::Basic {
            user: user.clone(),
            password: secret_from(args.jmap_password_file.as_ref(), "CLAPIER_JMAP_PASSWORD")?
                .context("--jmap-user needs --jmap-password-file or CLAPIER_JMAP_PASSWORD")?,
        },
        None => clapier::mail::Credentials::Bearer(
            secret_from(args.jmap_token_file.as_ref(), "CLAPIER_JMAP_TOKEN")?.context(
                "--jmap-url needs --jmap-token-file or CLAPIER_JMAP_TOKEN (or --jmap-user)",
            )?,
        ),
    };
    let jmap = clapier::mail::Jmap::new(url, credentials, &from).map_err(anyhow::Error::msg)?;
    info!("mail: through JMAP at {url}, from {from}");
    Ok(Some(std::sync::Arc::new(jmap)))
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
        .clone()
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
        .clone()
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

    let state = match (&args.state, &overlay) {
        (Some(state), _) => state.clone(),
        (None, Some(overlay)) => overlay.join("state"),
        (None, None) => anyhow::bail!("nowhere to keep accounts: pass --state DIR (or --overlay)"),
    };
    if args.hosted && args.public_origin.is_none() {
        anyhow::bail!(
            "--hosted needs --public-origin, the https:// address people open clapier at"
        );
    }
    let mailer = mailer(&args)?;
    if mailer.is_some() && args.public_origin.is_none() {
        warn!("mail is set up but no --public-origin: links cannot be built, nothing will be sent");
    }
    let passwords = match args.passwords {
        Some(Toggle::On) => true,
        Some(Toggle::Off) => false,
        None => !args.hosted,
    };
    let email_required = match args.email {
        Some(EmailRule::Required) => true,
        Some(EmailRule::Optional) => false,
        None => args.hosted,
    } && mailer.is_some();
    let quota = args
        .quota_mb
        .or(args.hosted.then_some(50))
        .map(|mb| mb * 1024 * 1024);

    if (args.db_status || args.backup.is_some()) && !state.join("clapier.db").exists() {
        anyhow::bail!("no accounts database in {} yet", state.display());
    }
    if let Some(to) = args.backup.as_ref().filter(|to| to.exists()) {
        anyhow::bail!("{} exists: a backup goes to a new file", to.display());
    }
    if args.db_status {
        let store = clapier_accounts::store::Store::open(&state).await?;
        let health = store.health().await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
        store.close().await;
        println!("{health}");
        return Ok(());
    }

    if let Some(to) = &args.backup {
        let store = clapier_accounts::store::Store::open(&state).await?;
        store
            .backup(to)
            .await
            .map_err(|e| anyhow::anyhow!("backup to {}: {e:?}", to.display()))?;
        store.close().await;
        println!(
            "{} written and checked: a whole copy of {}",
            to.display(),
            state.join("clapier.db").display()
        );
        return Ok(());
    }

    // a hosted clapier is open to all by default, where mail can prove the
    // addresses it opens to; without mail, by invitation
    let registration = args
        .registration
        .unwrap_or(if args.hosted && mailer.is_some() {
            clapier::Registration::Open
        } else {
            clapier::Registration::Invite
        });
    if args.hosted && registration == clapier::Registration::Open && mailer.is_none() {
        warn!("open registration without mail: nothing proves the addresses accounts give");
    }

    if let Some(login) = &args.recovery_codes_for {
        let store = clapier_accounts::store::Store::open(&state).await?;
        let (codes, kept) = clapier_accounts::secret::recovery_codes();
        let renewed = async {
            let mut d = store.write().await?;
            let id = d.by_login(login).await?.ok_or("unknown_login")?.id;
            d.set_recovery(&id, &kept).await?;
            d.commit().await
        }
        .await;
        store.close().await;
        renewed.map_err(|e| anyhow::anyhow!("{login}: {e:?}"))?;
        println!("New recovery codes for {login} (each works once; the old ones no longer do):");
        for code in codes {
            println!("  {code}");
        }
        println!("Sign in with one of them: the page then asks for a new way in.");
        return Ok(());
    }

    let app = AppState::start(clapier::Config {
        base: root.clone(),
        overlay: overlay.clone(),
        rabbit: args.rabbit,
        garenne,
        advertise: args.advertise.clone(),
        state: Some(state.clone()),
        hosted: args.hosted,
        public_origin: args.public_origin.clone(),
        passwords,
        registration,
        email_required,
        quota,
        ctl_port: 9998,
        mailer,
        lines: clapier_line::Config {
            max_lines: args.max_lines,
            ..clapier_line::Config::default()
        },
        claim_token_ttl: clapier::claim_token::TOKEN_TTL,
        services: clapier::services::Config {
            forecast: (args.weather_url != "off").then(|| args.weather_url.clone()),
            geocoding: args.geocoding_url.clone(),
            voice: clapier::services::voice::Config {
                piper: args.piper.clone(),
                voices: args.voices.clone(),
                lame: args.lame.clone(),
            },
        },
        lame: Some(args.lame.clone()),
    })
    .await?;
    tokio::spawn(clapier::line::follow(app.clone()));
    let hub = app.line.hub.clone();
    match app.store.health().await {
        Ok(health) => info!("{health}"),
        Err(e) => warn!("accounts database: no health to say ({e:?})"),
    }
    info!(
        "accounts in {}: {}{}{}",
        state.display(),
        if app.passkeys.is_some() {
            "passkeys"
        } else {
            "no passkeys (needs --public-origin, https or localhost)"
        },
        if passwords { ", passwords" } else { "" },
        if app.mail_ready() { ", mail" } else { "" },
    );
    if app
        .store
        .read()
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?
        .accounts_empty()
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?
    {
        match &app.setup_code {
            Some(code) => info!(
                "no account yet: the first one is made at {}/ with the code {code}",
                args.public_origin.as_deref().unwrap_or("")
            ),
            None => info!(
                "no account yet: the first visitor from this network makes it (and gets the rabbits already here)"
            ),
        }
    }
    // the hourly chores, the first right now
    let chores = app.clone();
    tokio::spawn(async move {
        loop {
            chores.keep_house().await;
            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        }
    });
    // what rabbits do by themselves: their hours, the weather, the voice
    tokio::spawn(clapier::services::schedule::run(app.clone()));
    if args.hosted {
        // The LAN's log channel is a broadcast nobody authenticates: on
        // the internet, anyone could send a pulse naming any MAC, or a
        // press. A hosted clapier hears its rabbits over their lines only.
        info!(
            "hosted: the log channel (udp {}) is not opened",
            args.pulse_port
        );
    } else if args.pulse_port != 0 {
        tokio::spawn(clapier::listen_pulses(app.clone(), args.pulse_port));
    }
    if args.poll_secs != 0 {
        tokio::spawn(clapier::poll_statuses(
            app.clone(),
            std::time::Duration::from_secs(args.poll_secs),
        ));
    }
    let router = clapier::router(app.clone());
    if let Some(addr) = args.line_tls {
        let config = clapier::line_tls::server_config(&app.line.keys.line)?;
        let listener = clapier::line_tls::TlsListener::bind(addr, config)
            .await
            .with_context(|| format!("cannot bind {addr} for the line over TLS"))?;
        let _ = app.line.tls_port.set(addr.port());
        info!(
            "the line over TLS on {addr}, pin {}",
            app.line.keys.line.pin()
        );
        if addr.port() != clapier::line_tls::PORT {
            warn!(
                "rabbits call the line over TLS on port {}: forward it to {addr}",
                clapier::line_tls::PORT
            );
        }
        // rabbits only on that port: no web app, no API
        let tls_router = clapier::rabbit_router(app.clone());
        tokio::spawn(async move {
            if let Err(e) = clapier::line_tls::serve(listener, tls_router).await {
                warn!("the line over TLS stopped: {e}");
            }
        });
    }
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
    // every connection under the port's limits (conns.rs), until asked to stop
    tokio::select! {
        _ = clapier::conns::serve(
            listener,
            router,
            clapier::conns::Gate::new(clapier::conns::Limits::PLAIN),
            None,
        ) => {}
        _ = shutdown_signal() => {}
    }
    // the rabbits are asked to call back spread over a minute
    hub.bye_all("clapier is restarting").await;
    // the planner's statistics kept, the log folded in and emptied
    app.store.close().await;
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
