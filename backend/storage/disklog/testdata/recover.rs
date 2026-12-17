//! Open a log directory as the Rust primary does and recover its one tenant.
use datamodel::control::ControlVerification;
use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().unwrap());
    let mat = PathBuf::from(args.next().unwrap());
    let log = blocklog::Log::open(&dir, 128 << 20).unwrap();
    let reader = log.reader();
    let tenants = reader.tenants();
    assert_eq!(tenants.len(), 1);
    let id = tenants[0];
    let page = matstate::PageSize::new(16384).unwrap();
    let mut engine = if mat.exists() {
        engine::Engine::open(&mat, page).unwrap()
    } else {
        engine::Engine::create(&mat, page).unwrap()
    };
    engine
        .recover_history(&reader, id, ControlVerification::Required)
        .unwrap();
    engine.sync().unwrap();
    let head = engine.head().unwrap();
    let control = engine.control().unwrap().unwrap();
    let hex: String = id.iter().map(|b| format!("{b:02x}")).collect();
    println!(
        "tenant {hex} head {} of {} in the files, write trust {:?}, leader node {}",
        head.block_seq.0,
        reader.head(&id),
        control.statement.policy.write_trust,
        control.statement.leader.node_id
    );
}
