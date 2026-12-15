//! Offline restore from a trusted copy of one physical backup prefix.
//! Block signing is host supplied. This tool checks framing and reproduces
//! the state roots, but cannot authenticate a source with no host keys.
use runtime::backup::Selection;
use std::path::PathBuf;

#[derive(clap::Args)]
pub(super) struct Restore {
    source: PathBuf,
    output: PathBuf,
    #[arg(long, conflicts_with = "tenant")]
    single: bool,
    #[arg(long)]
    tenant: Option<String>,
}

pub(super) fn run(args: Restore) -> anyhow::Result<()> {
    let selection = if let Some(tenant) = args.tenant {
        let mut id = [0; 32];
        hex::decode_to_slice(tenant, &mut id)?;
        Selection::Tenant(id)
    } else if args.single {
        Selection::Single
    } else {
        Selection::All
    };
    let tenants = runtime::restore(&args.source, &args.output, selection)?;
    println!(
        "Restored {} tenant(s) to {}",
        tenants.len(),
        args.output.display()
    );
    Ok(())
}
