use super::*;
use datamodel::Record;
use datamodel::authorisation::{self as auth, Facts};
use sha2::{Digest, Sha256};

#[test]
fn authority_is_scoped_ordered_and_restored_at_the_seal() -> Result<()> {
    let (file, mut engine) = File::create("scoped-commitment");
    let cluster = engine.verified().cluster_id;
    let cluster_head = engine.authorisation_head(0);
    let mut w = engine.open_block(1, 25)?;
    fixture(
        &mut w,
        vec![
            Mutation::Create(space(1, "first").into()),
            Mutation::Create(space(2, "second").into()),
        ],
    )?;
    let first = w.commit(&mut Log::default())?;
    let empty = engine.authorisation_evidence(1).unwrap();
    assert!(empty.verify(
        &crate::control::reference(first.block_seq.0, &first.seal),
        1,
        &Facts::new()
    ));
    assert!(engine.authorisation_evidence(3).is_none());
    let mut w = engine.open_block(1, 26)?;
    let account = |id, s, name: &str| SpaceServiceAccount {
        id,
        space_id: SpaceNumber(s),
        name: Label(name.into()),
    };
    let alice = account(1, 1, "alice");
    let bob = account(2, 1, "bob");
    let other = account(3, 2, "other");
    fixture(
        &mut w,
        vec![
            Mutation::Create(alice.clone().into()),
            Mutation::Create(bob.clone().into()),
            Mutation::Create(other.into()),
        ],
    )?;
    let renamed = account(1, 1, "carol");
    fixture(
        &mut w,
        vec![Mutation::Update {
            entity: renamed.clone().into(),
            version: 2,
        }],
    )?;
    let second = w.commit(&mut Log::default())?;
    let pin = crate::control::reference(second.block_seq.0, &second.seal);
    assert_eq!(engine.authorisation_head(0), cluster_head);
    assert_eq!(engine.authorisation_head(2).seq, 1);
    let a = engine.authorisation_evidence(1).unwrap();
    assert_eq!(a.head.seq, 2);
    let digest = |v: u32, value: &SpaceServiceAccount| {
        Sha256::new()
            .chain_update(v.to_be_bytes())
            .chain_update(value.encoded())
            .finalize()
            .into()
    };
    let mut facts = Facts::from([
        ((SPACE_SERVICE_ACCOUNT, 1), digest(1, &alice)),
        ((SPACE_SERVICE_ACCOUNT, 2), digest(1, &bob)),
    ]);
    let previous = auth::advance(
        &cluster,
        &empty.head,
        pin.block_seq,
        pin.write_seq - 1,
        26,
        auth::state(1, &facts),
    );
    facts.insert((SPACE_SERVICE_ACCOUNT, 1), digest(2, &renamed));
    assert_eq!(
        a.head,
        auth::advance(
            &cluster,
            &previous,
            pin.block_seq,
            pin.write_seq,
            26,
            auth::state(1, &facts)
        )
    );
    assert!(a.verify(&pin, 1, &facts));
    let mut substituted = a.clone();
    substituted.anchor.directory.reverse();
    assert!(!substituted.verify(&pin, 1, &facts));
    let mut duplicate = a.clone();
    duplicate.anchor.directory.push(auth::commitment(&a.head));
    assert!(!duplicate.anchor.contains(&a.head));
    assert!(!a.verify(&pin, 2, &facts));
    assert!(!empty.verify(&pin, 1, &Facts::new()));
    facts.remove(&(SPACE_SERVICE_ACCOUNT, 2));
    assert!(!a.verify(&pin, 1, &facts));
    let mut fork = a.clone();
    fork.head.history[0] ^= 1;
    assert!(!fork.verify(&pin, 1, &engine.authorisation_facts(1)));
    engine.sync()?;
    engine.close()?;
    let restored = file.reopen();
    assert_eq!(restored.authorisation_evidence(1).unwrap(), a);
    Ok(())
}
