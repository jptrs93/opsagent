{
  description = "OpenDeploy Rust session client for the local test mirror";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
  inputs.nix2container.url = "github:nlewo/nix2container";
  inputs.nix2container.inputs.nixpkgs.follows = "nixpkgs";

  outputs = { nixpkgs, nix2container, ... }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f system (import nixpkgs { inherit system; }));
    in
    {
      packages = forAllSystems (system: pkgs:
        let
          n2c = nix2container.packages.${system}.nix2container;
          # The orchestrator adds these two Linux binaries to its local Git snapshot.
          app = pkgs.runCommand "sessionclient" {
            nativeBuildInputs = [ pkgs.autoPatchelfHook ];
            buildInputs = [ pkgs.stdenv.cc.cc.lib ];
          } ''
            install -Dm755 ${./sessionclient} "$out/bin/sessionclient"
            install -Dm755 ${./session} "$out/bin/session"
            autoPatchelf -- "$out"
          '';
        in {
          default = n2c.buildImage {
            name = "opendeploy-test/sessionclient";
            config = {
              entrypoint = [ "${app}/bin/sessionclient" ];
              workingdir = "/";
            };
          };
          inherit app;
        });
    };
}
