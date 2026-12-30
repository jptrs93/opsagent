//! Write the exact 32 bytes to be signed by an external Ed25519 signer.
use datamodel::{entities::core::*, signing};
use std::{
    env,
    error::Error,
    io::{self, Write},
    num::{NonZeroU32, NonZeroU64},
};

const USAGE: &str = "expected CLUSTER_HEX SOURCE_ID SOURCE_VERSION followed by
  image ORIGIN VERSION MANIFEST_SHA256_HEX
  nix REPOSITORY COMMIT FLAKE_PATH [TARGET]";

fn digest<const N: usize>(value: &str) -> Result<[u8; N], hex::FromHexError> {
    let mut bytes = [0; N];
    hex::decode_to_slice(value, &mut bytes)?;
    Ok(bytes)
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let [cluster, id, version, kind, input @ ..] = args.as_slice() else {
        return Err(USAGE.into());
    };
    let pin = SourceRef {
        source_id: id.parse::<NonZeroU64>()?.get(),
        version: PositiveU32(version.parse::<NonZeroU32>()?.get()),
    };
    let (source, artifact) = match (kind.as_str(), input) {
        ("image", [image, version, manifest]) => (
            ContainerSource::RemoteImage(RemoteImage {
                image: NonEmptyString(image.clone()),
                version: Some(NonEmptyString(version.clone())),
            }),
            Some(digest(manifest)?),
        ),
        ("nix", [repo, commit, flake, target @ ..]) if target.len() <= 1 => {
            digest::<20>(commit)?;
            (
                ContainerSource::NixImageBuild(NixImageBuild {
                    repo: NonEmptyString(repo.clone()),
                    flake: flake.clone(),
                    target: target.first().cloned().map(NixTarget),
                    version: Some(NixCommit(commit.clone())),
                }),
                None,
            )
        }
        _ => return Err(USAGE.into()),
    };
    let message = signing::source_input(
        digest(cluster)?,
        &pin,
        signing::input_digest(&source),
        artifact,
    );
    io::stdout().write_all(&message)?;
    Ok(())
}
