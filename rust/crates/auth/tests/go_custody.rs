//! backend/lib/custody/custody_test.go holds the same constants. The Go
//! migration seals every record here, and this leader opens each of them.
use auth::vault::{MachineKeys, NodeKeys};
use custody::{Recipient, Share};
use datamodel::{
    Record,
    block::{AuthorKind, EventHeader, EventHeaderSession},
    block_codec::encoded_header,
    custody::Scope,
    entities::core::*,
    operation_id::client,
    protocols::{
        CustodialRelease, CustodyKeyContext, CustodySource, CustodySourceHolder, LocalInput,
        ReleaseContext, ReleaseContribution, ReleasePurpose, Requester, ShareRole,
    },
    signing::{custody_origin_from_hashes, part_hashes},
};

const TENANT: &str = "2c6d09acab7d3b2b6045c510600f331bcd4e7aeafec2cf78705a52038d4c740a";
const LEADER_KEY: &str = "4d657f4b58b5e220cfa4449355953be6de375987a4d8b6595c7cc232e9caadab";
const LEADER: u64 = 2;
const PRINCIPAL: u32 = 2;
const ENTITLEMENT: u32 = 1;
const TIME: i64 = 1_765_324_800_000;
const SHARE: &str = "0041e02a4299adc71c833f2d3575fe29f3b4f35ee53f6ff6679a39ee3ba22401";
const PUBLIC_KEY: &str = "aa52509282ed84a2ad6ff67bc6a66d94e90abb0b17214653f196affecd458e59";

fn h(s: &str) -> Vec<u8> {
    data_encoding::HEXLOWER.decode(s.as_bytes()).unwrap()
}

fn a(s: &str) -> [u8; 32] {
    h(s).try_into().unwrap()
}

const GUARD: [u8; 32] = [0x22; 32];

fn node_keys() -> NodeKeys {
    let node_keys = NodeKeys::new(
        MachineKeys::from_file(&[0x33; 128]).unwrap(),
        CustodySuite::Standard,
    );
    let guard = GuardKey {
        id: 1,
        version: PositiveU32(1),
        commitment: Some(custody::guard_commitment(&GUARD)),
    };
    assert!(node_keys.keep_guard(&guard, &GUARD).unwrap());
    node_keys
}

fn key(share: &Share, id: u64, space: Option<SpaceNumber>) -> CustodyKeyContext {
    let scope = space.map_or(Scope::Ingress, Scope::Space);
    share.context(None, a(TENANT), id, scope, 1).unwrap()
}

#[test]
fn guard_seals_keep_their_wire_tags() {
    let bytes = [0x08, 1, 0x12, 2, 0xaa, 0xbb, 0x1a, 1, 0xcc];
    let seal = GuardSeal::decode(&bytes).unwrap();
    assert_eq!(seal.guard_key_version, PositiveU32(1));
    assert_eq!(seal.ciphertext.0, [0xaa, 0xbb]);
    assert_eq!(seal.nonce.0, [0xcc]);
    assert_eq!(seal.encoded(), bytes);
}

fn sealed(
    key_id: u64,
    value: &str,
    wrap_hash: &str,
    guard_ciphertext: &str,
    nonce: u8,
) -> CustodialSealed {
    CustodialSealed {
        key_id,
        encrypted_value: NonEmptyBytes(h(value)),
        wrap_hash: a(wrap_hash),
        sealed_dek_wrap: GuardSeal {
            guard_key_version: PositiveU32(1),
            ciphertext: NonEmptyBytes(h(guard_ciphertext)),
            nonce: NonEmptyBytes(vec![nonce; 24]),
        },
    }
}

fn release(secret_id: u64, purpose: ReleasePurpose) -> ReleaseContext {
    ReleaseContext {
        cluster: a(TENANT),
        requester: Requester::Node,
        requester_id: LEADER,
        reference: SecretRef {
            secret_id,
            version: PositiveU32(1),
        },
        expires_at: 100,
        control_head: [4; 32],
        observed_block: 1,
        instance_id: None,
        purpose,
    }
}

fn store(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("go-custody-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
#[ignore = "the Go migration does not write key material in the new form yet"]
fn the_machine_key_opens_the_go_share_file() {
    let node_keys = node_keys();
    assert_eq!(node_keys.signing_key().public_key.0, h(LEADER_KEY));
    let share = Share::restore(CustodySuite::Standard, &h(SHARE)).unwrap();
    assert_eq!(share.public(), a(PUBLIC_KEY));
    assert_eq!(
        key(&share, 7, Some(SpaceNumber(3))).encoded(),
        h(
            "0a202c6d09acab7d3b2b6045c510600f331bcd4e7aeafec2cf78705a52038d4c740a10011a2c080710031801222412220a20aa52509282ed84a2ad6ff67bc6a66d94e90abb0b17214653f196affecd458e59"
        )
    );
    assert_eq!(
        key(&share, 8, None).encoded(),
        h(
            "0a202c6d09acab7d3b2b6045c510600f331bcd4e7aeafec2cf78705a52038d4c740a10011a2a08081801222412220a20aa52509282ed84a2ad6ff67bc6a66d94e90abb0b17214653f196affecd458e59"
        )
    );
    let dir = store("share");
    std::fs::write(
        dir.join(PUBLIC_KEY),
        h("0a1869696969696969696969696969696969696969696969696912305663eb10c1d3c1dcc93ce35cc2ec0e6f1e6449c583042a08c52fd421e35186d466be3da8a86021d23af4cc14f117b622"),
    )
    .unwrap();
    node_keys.attach_store(&dir).unwrap();
    let held = node_keys.share(a(PUBLIC_KEY)).unwrap();
    assert_eq!(held.material().to_vec(), h(SHARE));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "the Go migration does not write key material in the new form yet"]
fn a_secret_the_go_migration_sealed_opens() {
    let node_keys = node_keys();
    let share = Share::restore(CustodySuite::Standard, &h(SHARE)).unwrap();
    let source = CustodySource {
        holder: CustodySourceHolder::CustodyEntitlementId(ENTITLEMENT),
    };
    let signer = node_keys.signer();
    let signed = |_: &CustodyKeyContext, c: &ReleaseContribution, digest: &[u8; 32]| {
        c.author == PRINCIPAL && auth::vault::valid_signature(&h(LEADER_KEY), digest, &c.signature)
    };
    let space = sealed(
        7,
        "636363636363636363636363636363636363636363636363c4fed6cbcd04bac59d87951d68559f9a8f535a0060a2cc7c954b3bbf5a43f207a1c8ab925a0f569bc40dad",
        "03374a87e2ef7507cd8d797877db967f61acf54dd43af91873c1b469c5e7e863",
        "c88423c9a0b983fd31dff27aca7536d68b89ffbe07c56a47b9336327ba37a2f77d5fd01321cf3e28d573111b9d4a52a05998e68ec50d37be160d5ed4263c6fca0f22c963d121fed19a8bd06d0f673d83090a7da5aaa4b2f124c34c4b54c1b483c6753f55943127614142fd4e9778e78fad8a3ad137a26f27b27a417ae0e1eb442691f76e120ef7e404ebb321fc3850b16267593249d9ba7bc7b78a9b46200c4d21e5709c0ed80b220c756ed5fc51a2c94566345dcd26bf1c20f3335255b21fb98bc70836b0ce01f6a8081c5faca9c1c6981fb1b1ecd43b1946c1024581fd3cfd6bc5",
        0x67,
    );
    let system = sealed(
        8,
        "636363636363636363636363636363636363636363636363d1f89382c816a3d59c878a092142de9d9a12520039a5163f9206fe5b1943a626de243aad1a",
        "f1ad98c5db881daa60ce81bec4fb65317f33bc15e33e51cb9a84fa8f8302b0d4",
        "c88423c9a0b983fd31dff27aca7536d68b89ffbe07c56a47b9336327ba37a2f77d5fd01321cf3e28d573111b9d4a52a05998e68ec50d37be160d5ed46f04e37fd1c39f7ecf11f575cac522406bc9bebb8e2f94908e8c55820814e9ef72dd0c1eda8b4c5f9b35fec1a6af6e2d9778c63587a6495b88615ba11aab1b29f8faec6f3ec91d9bdce42932633eb5a1fa3b50b1dc5a87f384b075ca1292ef5844002ab488ce67f8e80d826a5bc4b493213479c498c6fec42f4337903d3994ceff2ed3d4",
        0x67,
    );
    assert_eq!(
        part_hashes(space.key_id, &space.encrypted_value.0, space.wrap_hash)[..2],
        [
            a("ca358758f6d27e6cf45272937977a748fd88391db679ceda7dc7bf1f005ee879"),
            a("5c3b52fb9736afec6b1bcdde9a9fedc11546f233f15c9d3f00c4572b53f3b648")
        ]
    );
    assert_eq!(
        custody::content_hash(space.key_id, &space.encrypted_value.0, space.wrap_hash),
        a("99dd7f0d4776651231747fd6a20d18324518b6dd18d53fa232bd3f17136c8f5d")
    );
    for (id, stored, context, origin, purpose, value) in [
        (
            12,
            &space,
            key(&share, 7, Some(SpaceNumber(3))),
            [0x61; 32],
            ReleasePurpose::RuntimeInput,
            &b"the value of a space secret"[..],
        ),
        (
            14,
            &system,
            key(&share, 8, None),
            [0; 32],
            ReleasePurpose::RuntimeInput,
            &b"an issued private key"[..],
        ),
    ] {
        assert!(
            node_keys
                .unwrap_key(id + 1, context.clone(), stored)
                .is_none()
        );
        let parts = node_keys.unwrap_key(id, context, stored).unwrap();
        assert!(custody::valid(&parts));
        assert_eq!(parts.wrap.origin, origin);
        assert_eq!(custody::wrap_hash(&parts), stored.wrap_hash);
        let recipient = Recipient::new().unwrap();
        let context = release(id, purpose);
        let custodian = share
            .contribute(
                ShareRole::Custodian,
                source,
                PRINCIPAL,
                &recipient.request(context.clone()),
                &parts,
                |digest| signer.sign(digest).as_ref().try_into().unwrap(),
            )
            .unwrap();
        let revealed = CustodialRelease {
            parts: parts.clone(),
            leader: None,
            custodian,
        };
        assert_eq!(
            recipient
                .decrypt(context.clone(), revealed, signed)
                .unwrap(),
            value
        );
        let input = LocalInput {
            parts,
            leader: None,
            source,
        };
        assert_eq!(
            recipient
                .open_input(context, input, &share, signed)
                .unwrap(),
            value
        );
    }
    let context = key(&share, 7, Some(SpaceNumber(3)));
    assert_eq!(
        node_keys
            .unwrap_key(12, context, &space)
            .unwrap()
            .wrap
            .encoded(),
        h(
            "0a203423e96f4a01eb9aed619f55495c4a8c0c04a3995ccdfeb009af0f24fa54730c124865656565656565656565656565656565656565656565656548f113695443ad95adb1866cfca75313738f604dff8f5a889bda5ba56cebdf165d2de6c091fdc657b92d0eb4ede1b8291a2076d6f6478a1b3004e9dc34f4dc367335a4e5db918861625da624612294ce020622200caeaee3bd1ae02db5ad9fbc10b6ac00092bc9ef291f5fcf6edb19b2d457b80532206161616161616161616161616161616161616161616161616161616161616161"
        )
    );
}

fn origin_write() -> (EventHeader, datamodel::wire::CoreMutation) {
    let header = EventHeader {
        author_kind: AuthorKind::User,
        author: 5,
        session: Some(EventHeaderSession::UserSessionId(9)),
        author_time: TIME,
        nonce: None,
        operation_id: client::SECRET_VALUE,
    };
    // Preserve the original Go migration vector, including its old inline filename.
    let first = datamodel::wire::CoreMutation {
        header: datamodel::block::MutationHeader {
            entity_type: datamodel::operations::EntityType::Secret as u32,
            entity_id: 0,
            kind: datamodel::block::MutationKind::Create,
            version: 1,
            source_id: 0,
        },
        unredacted: Some(h("120673616d706c651803")),
        commitments: vec![a(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        )],
    };
    (header, first)
}

#[test]
fn the_origin_of_a_write_is_the_one_the_go_migration_computes() {
    let (header, first) = origin_write();
    assert_eq!(
        encoded_header(&header),
        h("080110051a020809208080f6d8e06628b58004")
    );
    assert_eq!(
        first.mutation_hash(),
        a("6a48638d3227b8ae830ec50a87842cf4519dbf1854121dd8b046784604b3e83a")
    );
    assert_eq!(
        custody_origin_from_hashes(&header, first.mutation_hash(), None),
        a("837d5cc567cdd1892eb3d7eb44b0af1dc9ea7afb5006160715a5ba0688c4bfa0")
    );
}

/// The values backend/lib/custody/custody_test.go opens. Each run seals
/// anew: `cargo test -p auth --test go_custody -- --ignored --nocapture`.
#[test]
#[ignore]
fn print_values_sealed_by_rust() {
    let node_keys = node_keys();
    let recovery = datamodel::control::RecipientEntry {
        version: datamodel::control::EntityVersion(1),
        value: datamodel::control::WrappingRecipient {
            id: 1,
            wrapping_key: custody::RecoverySecret::new(
                datamodel::control::WrappingScheme::HpkeX25519,
                zeroize::Zeroizing::new([0x44; 32]),
            )
            .wrapping_key(),
        },
    };
    let share = Share::restore(CustodySuite::Standard, &h(SHARE)).unwrap();
    let context = key(&share, 7, Some(SpaceNumber(3)));
    let show = |name: &str, bytes: &[u8]| {
        println!("rust {name} = {}", data_encoding::HEXLOWER.encode(bytes));
    };
    let parts =
        custody::encrypt(context.clone(), [0x71; 32], b"sealed by the rust primary").unwrap();
    let Some(c) = node_keys.protect(21, PositiveU32(1), &parts) else {
        panic!()
    };
    assert_eq!(node_keys.unwrap_key(21, context.clone(), &c), Some(parts));
    show("encrypted value", &c.encrypted_value.0);
    show("wrap hash", &c.wrap_hash);
    show("guard seal", &c.sealed_dek_wrap.ciphertext.0);
    show("guard nonce", &c.sealed_dek_wrap.nonce.0);
    let dir = store("print");
    node_keys.attach_store(&dir).unwrap();
    node_keys.keep(share).unwrap();
    show("share file", &std::fs::read(dir.join(PUBLIC_KEY)).unwrap());
    std::fs::remove_dir_all(dir).unwrap();
    let copy = node_keys.recovery(&recovery, &context, None).unwrap();
    let datamodel::partitions::redacted::CustodialKeyRecoveryMaterial::Standard(s) =
        copy.redacted.material
    else {
        panic!()
    };
    let w = s.wrapped_private_key;
    show("recovery encapsulation", &w.encapsulation.0);
    show("recovery nonce", &w.nonce.0);
    show("recovery ciphertext", &w.ciphertext.0);
    let (header, first) = origin_write();
    show("origin header", &encoded_header(&header));
    show("origin mutation", &first.mutation_hash());
    show(
        "origin",
        &custody_origin_from_hashes(&header, first.mutation_hash(), None),
    );
}
