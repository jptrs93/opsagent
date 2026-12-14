//! Offline restore from a trusted copy of one physical backup prefix.
//! Block signing is host supplied. This tool checks framing and reproduces
//! the state roots, but cannot authenticate a source with no host keys.
use runtime::backup::{self, Selection};
use std::{env, io, path::Path};

fn main() -> io::Result<()> {
    let usage = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: restore <history directory> <new data directory> [--single | --tenant <64 hex digits>]",
        )
    };
    let mut args = env::args().skip(1);
    let source = args.next().ok_or_else(usage)?;
    let output = args.next().ok_or_else(usage)?;
    let selection = match args.next().as_deref() {
        None => Selection::All,
        Some("--single") => Selection::Single,
        Some("--tenant") => {
            let mut id = [0; 32];
            hex::decode_to_slice(args.next().ok_or_else(usage)?, &mut id).map_err(|_| usage())?;
            Selection::Tenant(id)
        }
        _ => return Err(usage()),
    };
    if args.next().is_some() {
        return Err(usage());
    }
    let tenants = backup::restore_with(
        Path::new(&source),
        Path::new(&output),
        selection,
        |dir, log| {
            for id in log.tenants() {
                let name = hex::encode(id);
                let mut engine = engine::Engine::create(
                    dir.join(format!("{name}.mat")),
                    matstate::PageSize::new(16384).unwrap(),
                )
                .map_err(io::Error::other)?;
                engine
                    .recover_log(log, id, |_, _| Ok(()))
                    .map_err(io::Error::other)?;
                engine.close().map_err(io::Error::other)?;
            }
            Ok(())
        },
    )?;
    println!("Restored {} tenant(s) to {output}", tenants.len());
    Ok(())
}
