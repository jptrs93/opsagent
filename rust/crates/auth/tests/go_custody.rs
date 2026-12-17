//! backend/lib/custody/custody_test.go holds the same constants. The Go
//! migration seals every record here, and this primary opens each of them.
use auth::{
    credentials::Credential,
    vault::{Master, valid_offer, valid_signature},
};
use custody::{Recipient, Share};
use datamodel::{
    Record,
    block::{AuthorKind, EventHeader, EventHeaderSession},
    block_codec::{encoded_header, mutation_hash},
    entities::core::*,
    operation_id::{client, cluster},
    operations::Mutation,
    protocols::{
        AuthoredWrite, CustodialRelease, CustodyKeyContext, CustodySource, LocalInput,
        PreparedRoot, ReleaseContext, ReleasePurpose, Requester, ShareRole,
    },
    signing::{custody_origin, part_hashes},
};
use sha2::{Digest, Sha256};

const CODE: &[u8] = b"AAAAA-BBBBB-CCCCC-DDDDD-EEEEE-FFFFF-GGGGG-HHHHH-IIIII-JJJJJ-KK";
const TENANT: &str = "2c6d09acab7d3b2b6045c510600f331bcd4e7aeafec2cf78705a52038d4c740a";
const LEADER_KEY: &str = "4d657f4b58b5e220cfa4449355953be6de375987a4d8b6595c7cc232e9caadab";
const LEADER: u64 = 2;
const ASSIGNMENT: u64 = 1;
const TIME: i64 = 1_765_324_800_000;
const SHARE: &str = "0041e02a4299adc71c833f2d3575fe29f3b4f35ee53f6ff6679a39ee3ba22401";
const PUBLIC_KEY: &str = "aa52509282ed84a2ad6ff67bc6a66d94e90abb0b17214653f196affecd458e59";

fn h(s: &str) -> Vec<u8> {
    data_encoding::HEXLOWER.decode(s.as_bytes()).unwrap()
}

fn a(s: &str) -> [u8; 32] {
    h(s).try_into().unwrap()
}

fn root() -> RootKey {
    RootKey {
        id: 1,
        kdf_salt: NonEmptyBytes((1..=16).collect()),
        recovery_public_key: WrapKey {
            scheme: RecoveryScheme::HpkeX25519,
            public_key: NonEmptyBytes(h(
                "a735fb21b601090034867263fbe027d50df176655930b067e6e73cffd3591038",
            )),
        },
        smk_recovery: SmkRecovery::Symmetric,
        revoked_at: None,
        signing_public_key: a("7e8ec3c54ce04ac0fb8421729caa3eb45f086881311d30c6d35e93b6d89cf4ea"),
    }
}

fn slot(purpose: KeyPurpose, recipient: SecretKeyslotRecipient) -> SecretKeyslot {
    SecretKeyslot::from(LogicalSecretKeyslot {
        id: 0,
        purpose,
        key_version: PositiveU32(1),
        recipient,
    })
}

fn wrap(nonce: u8, ciphertext: &str) -> SymmetricWrap {
    SymmetricWrap {
        nonce: NonEmptyBytes(vec![nonce; 24]),
        ciphertext: NonEmptyBytes(h(ciphertext)),
    }
}

fn machine_slots() -> Vec<SecretKeyslot> {
    let machine = |nonce, ciphertext| {
        SecretKeyslotRecipient::Machine(Machine {
            node_id: LEADER,
            wrap: wrap(nonce, ciphertext),
        })
    };
    vec![
        slot(
            KeyPurpose::PrimaryMaster,
            machine(
                0x6a,
                "6a60db857de6c879fe751c1dfa2a33a3d160983124bb0d2ddbb9d0101f21b8a86e0d97cdad39497894a368bc73cb2336ab9bb783f20ffceb154ebe9909febadc3976c3cd003615f0556328a58c03e39c",
            ),
        ),
        slot(
            KeyPurpose::Keeper,
            machine(
                0x6b,
                "f74a08744da948b239db0afc1af9a25638e4721b51796ae39509b6c3cf4ca23fd6284db31569f8045f77a9539c57a89b",
            ),
        ),
    ]
}

fn master() -> Master {
    Master::from_machine(
        a(TENANT),
        CustodySuite::Standard,
        LEADER,
        &Credential(vec![0x33; 32]),
        &machine_slots(),
    )
    .unwrap()
}

fn key(share: &Share, id: u64, space: Option<SpaceNumber>) -> CustodyKeyContext {
    share.context(None, a(TENANT), id, space, 1).unwrap()
}

fn sealed(key_id: u64, value: &str, wrap_hash: &str, keeper: &str, nonce: u8) -> CustodialSealed {
    CustodialSealed {
        key_id,
        encrypted_value: NonEmptyBytes(h(value)),
        wrap_hash: a(wrap_hash),
        sealed_dek_wrap: KeeperSeal {
            keeper_key_version: PositiveU32(1),
            ciphertext: NonEmptyBytes(h(keeper)),
            nonce: NonEmptyBytes(vec![nonce; 24]),
        },
    }
}

fn release(secret_id: u64, sealed: &CustodialSealed, purpose: ReleasePurpose) -> ReleaseContext {
    ReleaseContext {
        custodial: true,
        issued_at: 10,
        cluster: a(TENANT),
        requester: Requester::Node,
        requester_id: LEADER,
        reference: SecretRef {
            secret_id,
            version: PositiveU32(1),
        },
        content_hash: custody::content_hash(
            sealed.key_id,
            &sealed.encrypted_value.0,
            sealed.wrap_hash,
        ),
        expires_at: 100,
        observed_core_head: [0; 32],
        purpose,
    }
}

fn recovery() -> AsymmetricWrap {
    AsymmetricWrap {
        encapsulation: NonEmptyBytes(h(
            "dccf9fc001b345c77474e76e1021bde04f7ea0ed8ee61f7f6f1a4e47a5af2f5493b58e92d141646a0bdab9d44eba5e08664ec05dcadfa9242f74d7821c336a8962f3f9faf2ddfed037da671b958b28b7",
        )),
        nonce: NonEmptyBytes(vec![0x55; 24]),
        ciphertext: NonEmptyBytes(h(
            "c112b004ba3125120563fa69f18db2cdf44ddc51bc1cae2f0b52313a2f16521e022a63dc0532630229fce301800c7115",
        )),
    }
}

fn store(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("go-custody-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_machine_key_opens_the_go_machine_slots_and_share_file() {
    let master = master();
    assert_eq!(master.signing_public_key().0, h(LEADER_KEY));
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
    master.attach_store(&dir).unwrap();
    let held = master.share(a(PUBLIC_KEY)).unwrap();
    assert_eq!(held.material().to_vec(), h(SHARE));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_secret_the_go_migration_sealed_opens() {
    let master = master();
    let share = Share::restore(CustodySuite::Standard, &h(SHARE)).unwrap();
    let source = CustodySource::CustodyAssignmentId(ASSIGNMENT);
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
            ReleasePurpose::IngressCertificate,
            &b"an issued private key"[..],
        ),
    ] {
        assert!(master.unwrap_key(id + 1, context.clone(), stored).is_none());
        let parts = master.unwrap_key(id, context, stored).unwrap();
        assert!(custody::valid(&parts));
        assert_eq!(parts.wrap.origin, origin);
        assert_eq!(custody::wrap_hash(&parts), stored.wrap_hash);
        let recipient = Recipient::new().unwrap();
        let context = release(id, stored, purpose);
        let custodian = share
            .contribute(
                ShareRole::Custodian,
                source,
                &recipient.request(context.clone()),
                &parts,
            )
            .unwrap();
        let revealed = CustodialRelease {
            parts: parts.clone(),
            primary: None,
            custodian,
        };
        assert_eq!(recipient.decrypt(context.clone(), revealed).unwrap(), value);
        let input = LocalInput {
            parts,
            primary: None,
            source,
        };
        assert_eq!(recipient.open_input(context, input, &share).unwrap(), value);
    }
    let context = key(&share, 7, Some(SpaceNumber(3)));
    assert_eq!(
        master
            .unwrap_key(12, context, &space)
            .unwrap()
            .wrap
            .encoded(),
        h(
            "0a203423e96f4a01eb9aed619f55495c4a8c0c04a3995ccdfeb009af0f24fa54730c124865656565656565656565656565656565656565656565656548f113695443ad95adb1866cfca75313738f604dff8f5a889bda5ba56cebdf165d2de6c091fdc657b92d0eb4ede1b8291a2076d6f6478a1b3004e9dc34f4dc367335a4e5db918861625da624612294ce020622200caeaee3bd1ae02db5ad9fbc10b6ac00092bc9ef291f5fcf6edb19b2d457b80532206161616161616161616161616161616161616161616161616161616161616161"
        )
    );
    let primary = SecretSealed::PrimarySealed(PrimarySealed {
        master_key_version: PositiveU32(1),
        ciphertext: NonEmptyBytes(h(
            "e840452a63f69c48adef27a55f51d5cb1d09cf8ef16535dbd42380d325ff5e8e12ea33",
        )),
        nonce: NonEmptyBytes(vec![0x68; 24]),
    });
    assert_eq!(master.unseal(13, &primary).unwrap(), b"a system credential");
    assert!(master.unseal(12, &primary).is_none());
}

#[test]
fn the_root_recovers_a_key_the_go_migration_minted() {
    let share = Share::restore(CustodySuite::Standard, &h(SHARE)).unwrap();
    let context = key(&share, 7, Some(SpaceNumber(3)));
    let root = root();
    let code = Credential(CODE.to_vec());
    let recovery = recovery();
    assert_eq!(
        <[u8; 32]>::from(Sha256::digest(recovery.encoded())),
        a("ee10947a556f1088330f7449f5d11abd71496eccd964dd6418814c802a5182b5")
    );
    let terms = MintTerms {
        cluster: a(TENANT),
        leader: LEADER,
        leadership_epoch: 1,
        assignment_id: ASSIGNMENT,
        suite: CustodySuite::Standard,
        key_id: 7,
        space_id: Some(SpaceNumber(3)),
        key_epoch: PositiveU64(1),
        root_id: 1,
        recovery_key_hash: Sha256::digest(root.recovery_public_key.encoded()).into(),
        primary_point: None,
        attempt: [0x52; 32],
    };
    assert_eq!(
        terms.encoded(),
        h(
            "0a202c6d09acab7d3b2b6045c510600f331bcd4e7aeafec2cf78705a52038d4c740a10021801200128013007380340014801522029561ae2c999c358718abe9915fc1933a4d554ce40c394b9b68c440cb23d11f962205252525252525252525252525252525252525252525252525252525252525252"
        )
    );
    assert_eq!(
        terms.digest(),
        a("8a0d488587a904aa9965850224547fb6e7e73f50b0145632ec4f3640c125e6c5")
    );
    let offer = MintOffer {
        terms,
        signature: Some(NonEmptyBytes(h(
            "fc7b041634b5646fb65ab42ffa76d6f665f20209a51a9118ac078f43a4b2f3ca88be8dab3b889f28a44a3919d7ede969675c419ee58051b5c8b0f92bc06f6901",
        ))),
    };
    let leader = ControlMember {
        node_id: LEADER,
        signing_public_key: NonEmptyBytes(h(LEADER_KEY)),
    };
    assert!(valid_offer(&offer, &leader));
    let contribution = CustodianContribution {
        id: 0,
        offer: offer.clone(),
        custodian_point: a(PUBLIC_KEY),
        proof: ShareProof {
            challenge: a("3d2f4ff28c11d7923faed1e897d15d4b98fbf6ac8c92104b124ea5977804e107"),
            response: a("d09e921dcc88ede6d010dc45cff266a3f826ae4e4aed03eb108a6bbf23ef5903"),
            second_response: None,
        },
        recovery_hash: a("ee10947a556f1088330f7449f5d11abd71496eccd964dd6418814c802a5182b5"),
    };
    assert_eq!(
        contribution.encoded(),
        h(
            "12ba010a760a202c6d09acab7d3b2b6045c510600f331bcd4e7aeafec2cf78705a52038d4c740a10021801200128013007380340014801522029561ae2c999c358718abe9915fc1933a4d554ce40c394b9b68c440cb23d11f9622052525252525252525252525252525252525252525252525252525252525252521240fc7b041634b5646fb65ab42ffa76d6f665f20209a51a9118ac078f43a4b2f3ca88be8dab3b889f28a44a3919d7ede969675c419ee58051b5c8b0f92bc06f69011a20aa52509282ed84a2ad6ff67bc6a66d94e90abb0b17214653f196affecd458e5922440a203d2f4ff28c11d7923faed1e897d15d4b98fbf6ac8c92104b124ea5977804e1071220d09e921dcc88ede6d010dc45cff266a3f826ae4e4aed03eb108a6bbf23ef59032a20ee10947a556f1088330f7449f5d11abd71496eccd964dd6418814c802a5182b5"
        )
    );
    assert_eq!(
        custody::confirm_mint(&offer, None, ASSIGNMENT, &contribution.confirmation()),
        Some((context.clone(), None))
    );
    let signature = NonEmptyBytes(h(
        "c5369fda23ec635ad0ef33fb2b4d8b6f9cc14a3a8fdf694738498f7f038906aa9c01fe9dee73a3c730821743c399125e01640092b50b4a359b5ec150053c850b",
    ));
    let write = AuthoredWrite {
        author_kind: AuthorKind::Node,
        author: LEADER,
        author_time: TIME,
        session: None,
        mutations: vec![Mutation::Create(contribution.clone().into()).into()],
        signature: Some(signature.clone()),
    };
    assert_eq!(write.mint_contribution(&recovery), Some(contribution));
    let digest = write.node_digest(&a(TENANT), cluster::ACQUIRE_CUSTODY);
    assert_eq!(
        digest,
        a("cc54eaa1d890450563e2de3edf8cf664ac61e1c57b8c762c104f3c233d7e500e")
    );
    assert!(valid_signature(
        &leader.signing_public_key,
        &digest,
        &signature
    ));

    let record = CustodialKeyRecovery::from(LogicalCustodialKeyRecovery {
        id: 0,
        key_id: 7,
        root_key_id: 1,
        material: CustodialKeyRecoveryMaterial::Standard(Standard {
            wrapped_private_key: recovery,
        }),
    });
    let recovery_slot = |purpose, nonce, ciphertext| {
        slot(
            purpose,
            SecretKeyslotRecipient::Recovery(Recovery {
                root_key_id: 1,
                wrap: RecoveryWrap::SymmetricWrap(wrap(nonce, ciphertext)),
            }),
        )
    };
    let copies = PreparedRoot {
        root,
        slots: vec![
            recovery_slot(
                KeyPurpose::PrimaryMaster,
                0x66,
                "974820ccd2b4d19bdafc3931f320a93b15b52162c5c44c54580b1593721de4547aa5d2da06438e18dff2f40a3e63e7449c7f0ad6616237b89818e1783884de5abb0f5505f384104dfa89fb4b3952f3ba",
            ),
            recovery_slot(
                KeyPurpose::Keeper,
                0x77,
                "7b6127d6b9c3d02d882706fcf20ade13b3e8f4a6adba0fe3d605cdfa4e3572bc248bde679698ffe89291f350bf468fca",
            ),
        ],
        custody: vec![record],
    };
    let assignment = CustodyAssignment {
        id: ASSIGNMENT,
        holder: CustodyAssignmentHolder::NodeId(LEADER),
        spaces: CustodyAssignmentSpaces::AllSpaces(AllSpaces {}),
        system: true,
    };
    let (restored, pairs) = Master::restore(
        a(TENANT),
        CustodySuite::Standard,
        &copies,
        &code,
        std::slice::from_ref(&context.key),
        &assignment,
    )
    .unwrap();
    assert!(pairs.is_empty());
    let held = restored.share(a(PUBLIC_KEY)).unwrap();
    assert_eq!(held.material().to_vec(), h(SHARE));
}

fn origin_write() -> (EventHeader, datamodel::block::Mutation) {
    let header = EventHeader {
        author_kind: AuthorKind::User,
        author: 5,
        session: Some(EventHeaderSession::UserSessionId(9)),
        author_time: TIME,
        operation_id: client::SECRET_VALUE,
    };
    let secret = Secret::from(LogicalSecret {
        id: 0,
        key: FileName("sample".into()),
        space_id: Some(SpaceNumber(3)),
        directory_id: None,
        sealed: None,
        value: None,
    });
    (header, Mutation::Create(secret.into()).into())
}

#[test]
fn the_origin_of_a_write_is_the_one_the_go_migration_computes() {
    let (header, first) = origin_write();
    assert_eq!(
        encoded_header(&header),
        h("080110051a020809208080f6d8e06628b58004")
    );
    assert_eq!(
        mutation_hash(&first),
        a("6a48638d3227b8ae830ec50a87842cf4519dbf1854121dd8b046784604b3e83a")
    );
    assert_eq!(
        custody_origin(&header, &first),
        a("837d5cc567cdd1892eb3d7eb44b0af1dc9ea7afb5006160715a5ba0688c4bfa0")
    );
}

/// The values backend/lib/custody/custody_test.go opens. Each run seals
/// anew: `cargo test -p auth --test go_custody -- --ignored --nocapture`.
#[test]
#[ignore]
fn print_values_sealed_by_rust() {
    let master = master();
    let root = root();
    let share = Share::restore(CustodySuite::Standard, &h(SHARE)).unwrap();
    let context = key(&share, 7, Some(SpaceNumber(3)));
    let show = |name: &str, bytes: &[u8]| {
        println!("rust {name} = {}", data_encoding::HEXLOWER.encode(bytes));
    };
    let parts =
        custody::encrypt(context.clone(), [0x71; 32], b"sealed by the rust primary").unwrap();
    let Some(SecretSealed::CustodialSealed(c)) = master.protect(21, &parts) else {
        panic!()
    };
    assert_eq!(master.unwrap_key(21, context.clone(), &c), Some(parts));
    show("encrypted value", &c.encrypted_value.0);
    show("wrap hash", &c.wrap_hash);
    show("keeper seal", &c.sealed_dek_wrap.ciphertext.0);
    show("keeper nonce", &c.sealed_dek_wrap.nonce.0);
    let Some(SecretSealed::PrimarySealed(p)) = master.seal(22, b"a credential sealed by rust")
    else {
        panic!()
    };
    show("primary sealed", &p.ciphertext.0);
    show("primary nonce", &p.nonce.0);
    let dir = store("print");
    master.attach_store(&dir).unwrap();
    master.keep(share).unwrap();
    show("share file", &std::fs::read(dir.join(PUBLIC_KEY)).unwrap());
    std::fs::remove_dir_all(dir).unwrap();
    let copy = master.recovery(&root, &context, None).unwrap();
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
    show("origin mutation", &mutation_hash(&first));
    show("origin", &custody_origin(&header, &first));
}
