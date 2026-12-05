//! Rabbits paired and the relations between households, in the store:
//! one partner each, within a household or on an accepted relation,
//! never with a rabbit one does not own; codes used once; blocks; what
//! goes when a rabbit is let go or a relation ends.

use clapier_accounts::Id;
use clapier_accounts::store::{Db, Fail, Store};

const GAREN: &str = "0019db000001";
const NOISETTE: &str = "0019db000003";
const POMPON: &str = "0019db000002";
const CAPUCINE: &str = "0019db000004";

async fn both() -> Vec<(Store, Option<tempfile::TempDir>)> {
    let dir = tempfile::tempdir().unwrap();
    let file = Store::open(dir.path()).await.unwrap();
    vec![(Store::memory().await, None), (file, Some(dir))]
}

/// Léa's household owns Garen and Noisette, Tom's Pompon and Capucine.
async fn two_homes(d: &mut Db) -> (Id, Id, Id, Id) {
    let lea = d.create_account("Léa").await.unwrap();
    let tom = d.create_account("Tom").await.unwrap();
    let h1 = d.create_household("Chez Léa", &lea).await.unwrap();
    let h2 = d.create_household("Chez Tom", &tom).await.unwrap();
    for (mac, h, who) in [
        (GAREN, &h1, &lea),
        (NOISETTE, &h1, &lea),
        (POMPON, &h2, &tom),
        (CAPUCINE, &h2, &tom),
    ] {
        d.claim(mac, h, Some(who)).await.unwrap();
    }
    (lea, tom, h1, h2)
}

fn refused(code: &'static str) -> Fail {
    Fail::Refused(code)
}

async fn partner(d: &mut Db, mac: &str) -> Option<String> {
    d.partner_of(mac).await.unwrap().map(|p| p.partner)
}

#[tokio::test]
async fn two_rabbits_of_one_household_pair_and_part() {
    for (store, _dir) in both().await {
        let mut d = store.write().await.unwrap();
        let (lea, _, h1, h2) = two_homes(&mut d).await;
        // never with a rabbit of another household, nor with itself
        assert_eq!(
            d.pair_within(&h1, GAREN, POMPON, &lea).await.unwrap_err(),
            refused("unknown_rabbit")
        );
        assert_eq!(
            d.pair_within(&h2, GAREN, NOISETTE, &lea).await.unwrap_err(),
            refused("unknown_rabbit")
        );
        assert_eq!(
            d.pair_within(&h1, GAREN, GAREN, &lea).await.unwrap_err(),
            refused("pair_self")
        );
        d.pair_within(&h1, GAREN, NOISETTE, &lea).await.unwrap();
        assert_eq!(partner(&mut d, GAREN).await.as_deref(), Some(NOISETTE));
        assert_eq!(partner(&mut d, NOISETTE).await.as_deref(), Some(GAREN));
        assert!(
            d.partner_of(GAREN)
                .await
                .unwrap()
                .unwrap()
                .relation
                .is_none()
        );
        // one partner each
        assert_eq!(
            d.pair_within(&h1, NOISETTE, GAREN, &lea).await.unwrap_err(),
            refused("rabbit_paired")
        );
        // unpaired from either side, both are free
        assert!(d.unpair(&h1, NOISETTE).await.unwrap());
        assert_eq!(partner(&mut d, GAREN).await, None);
        assert!(!d.unpair(&h1, NOISETTE).await.unwrap());
        // a rabbit let go takes its pair with it
        d.pair_within(&h1, GAREN, NOISETTE, &lea).await.unwrap();
        d.release(NOISETTE).await.unwrap();
        assert_eq!(partner(&mut d, GAREN).await, None);
        d.commit().await.unwrap();
    }
}

#[tokio::test]
async fn households_relate_by_a_code_used_once_then_each_offers_a_rabbit() {
    for (store, _dir) in both().await {
        let mut d = store.write().await.unwrap();
        let (lea, tom, h1, h2) = two_homes(&mut d).await;
        let (code, r) = d.propose(&h1, &lea).await.unwrap();
        assert!(d.related(&h1, &h2).await.unwrap().is_none());
        // nothing before acceptance: no offer on an open invitation
        assert_eq!(
            d.offer(&r.id, &h1, Some(GAREN), &lea).await.unwrap_err(),
            refused("unknown_relation")
        );
        assert_eq!(
            d.accept_relation(&code, &h1).await.unwrap_err(),
            refused("relation_own")
        );
        // typed by hand, in lower case with spaces, it is the same code
        let typed = code.to_lowercase().replace('-', " ");
        let accepted = d.accept_relation(&typed, &h2).await.unwrap();
        assert_eq!(accepted.accepter.as_ref(), Some(&h2));
        assert_eq!(accepted.other(&h2), Some(&h1));
        assert_eq!(
            d.accept_relation(&code, &h2).await.unwrap_err(),
            refused("relation_invitation_unknown"),
            "used once"
        );
        // one relation between two households
        let (again, _) = d.propose(&h2, &tom).await.unwrap();
        assert_eq!(
            d.accept_relation(&again, &h1).await.unwrap_err(),
            refused("relation_exists")
        );
        // a side offers only its own rabbits
        assert_eq!(
            d.offer(&r.id, &h1, Some(POMPON), &lea).await.unwrap_err(),
            refused("unknown_rabbit")
        );
        assert_eq!(d.offer(&r.id, &h1, Some(GAREN), &lea).await.unwrap(), None);
        assert_eq!(
            partner(&mut d, GAREN).await,
            None,
            "waits for the other side"
        );
        let p = d
            .offer(&r.id, &h2, Some(POMPON), &tom)
            .await
            .unwrap()
            .unwrap();
        assert_eq!((p.mac.as_str(), p.partner.as_str()), (POMPON, GAREN));
        assert_eq!(p.relation.as_ref(), Some(&r.id));
        assert_eq!(partner(&mut d, GAREN).await.as_deref(), Some(POMPON));
        // an offered rabbit is taken: it pairs with nobody else at home
        assert_eq!(
            d.pair_within(&h1, GAREN, NOISETTE, &lea).await.unwrap_err(),
            refused("rabbit_paired")
        );
        // Tom changes his mind: Capucine instead of Pompon
        d.offer(&r.id, &h2, Some(CAPUCINE), &tom).await.unwrap();
        assert_eq!(partner(&mut d, GAREN).await.as_deref(), Some(CAPUCINE));
        assert_eq!(partner(&mut d, POMPON).await, None);
        // Léa unpairs Garen: her offer goes, Tom's stays
        assert!(d.unpair(&h1, GAREN).await.unwrap());
        assert_eq!(partner(&mut d, CAPUCINE).await, None);
        assert_eq!(
            d.offers(&r.id).await.unwrap(),
            vec![(h2.clone(), CAPUCINE.to_string())]
        );
        // offered again, paired again; then the relation ends: all of it goes
        d.offer(&r.id, &h1, Some(NOISETTE), &lea)
            .await
            .unwrap()
            .unwrap();
        d.end_relation(&r.id, &h2, false).await.unwrap();
        assert_eq!(partner(&mut d, NOISETTE).await, None);
        assert!(d.offers(&r.id).await.unwrap().is_empty());
        // Léa sees nothing left; Tom, his own invitation still open
        assert!(d.relations_of(&h1).await.unwrap().is_empty());
        assert_eq!(d.relations_of(&h2).await.unwrap().len(), 1);
        d.commit().await.unwrap();
    }
}

#[tokio::test]
async fn a_block_refuses_what_comes_from_the_blocked_and_says_nothing_to_them() {
    for (store, _dir) in both().await {
        let mut d = store.write().await.unwrap();
        let (lea, tom, h1, h2) = two_homes(&mut d).await;
        // Tom turns Léa's invitation down and blocks her household
        let (code, _) = d.propose(&h1, &lea).await.unwrap();
        d.decline_relation(&code, &h2, true).await.unwrap();
        assert_eq!(
            d.accept_relation(&code, &h2).await.unwrap_err(),
            refused("relation_invitation_unknown")
        );
        assert_eq!(d.blocks_of(&h2).await.unwrap()[0].0, h1);
        // her next one: Tom is told he blocked her
        let (code, _) = d.propose(&h1, &lea).await.unwrap();
        assert_eq!(
            d.accept_relation(&code, &h2).await.unwrap_err(),
            refused("relation_blocked")
        );
        // his own, taken by Léa: she is told nothing but that it is unknown
        let (code, _) = d.propose(&h2, &tom).await.unwrap();
        assert_eq!(
            d.accept_relation(&code, &h1).await.unwrap_err(),
            refused("relation_invitation_unknown")
        );
        // unblocked, it works
        d.unblock(&h2, &h1).await.unwrap();
        let (code, _) = d.propose(&h1, &lea).await.unwrap();
        let r = d.accept_relation(&code, &h2).await.unwrap();
        // ended with a block from Léa's side this time
        d.end_relation(&r.id, &h1, true).await.unwrap();
        assert!(d.blocked_between(&h1, &h2).await.unwrap());
        assert!(d.related(&h1, &h2).await.unwrap().is_none());
        // a household that is not in a relation cannot end it, nor offer on it
        let (code, _) = d.propose(&h2, &tom).await.unwrap();
        d.unblock(&h1, &h2).await.unwrap();
        let r = d.accept_relation(&code, &h1).await.unwrap();
        let lone = d.create_account("Zoé").await.unwrap();
        let h3 = d.create_household("Chez Zoé", &lone).await.unwrap();
        assert_eq!(
            d.end_relation(&r.id, &h3, false).await.unwrap_err(),
            refused("unknown_relation")
        );
        assert_eq!(
            d.offer(&r.id, &h3, None, &lone).await.unwrap_err(),
            refused("unknown_relation")
        );
        // a household deleted takes its relations with it
        d.delete_household(&h2).await.unwrap();
        assert!(d.relation(&r.id).await.unwrap().is_none());
        d.commit().await.unwrap();
    }
}
