# Approving a source input

Create the source first. Choose signed input verification and enter one or
more Ed25519 public keys as 64 hexadecimal characters each. Record the
cluster ID, source ID and definition version. Use the source owner’s exact
origin string and the version text that the deployment will contain.

From `rust/`, prepare the message for one of the following inputs.

```sh
# OCI image, with the manifest SHA-256 as 64 hex digits without the prefix
cargo run --quiet -p sources --example source-input -- \
  "$CLUSTER_ID" "$SOURCE_ID" "$VERSION" image "$ORIGIN" "$TAG" "$MANIFEST_SHA256" > input.bin

# Nix build, with the full Git commit and an optional final target argument
cargo run --quiet -p sources --example source-input -- \
  "$CLUSTER_ID" "$SOURCE_ID" "$VERSION" nix "$ORIGIN" "$COMMIT" "$FLAKE_PATH" "$TARGET" > input.bin
```

Omit `"$TARGET"` when the deployment uses the default target. Have the
authorised signer sign the 32 raw bytes of `input.bin` directly with
Ed25519. Enter the resulting 64-byte signature in the deployment editor
as 128 hexadecimal characters. The example never reads a private key.

An image approval binds its manifest digest. A Nix approval covers the
build inputs and makes no claim about the resulting binary. Availability
and fetch credentials follow the current source. An existing deployment
keeps the verification policy it pinned. Changing the input requires the
current definition and a new signature if that definition requires one.
