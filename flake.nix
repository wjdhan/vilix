{
  description = "Vilix: a hard fork of Helix with complete Vim key bindings.";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
      ...
    }:
    let
      inherit (nixpkgs) lib;
      eachSystem = lib.genAttrs lib.systems.flakeExposed;
      pkgsFor = eachSystem (
        system:
        import nixpkgs {
          localSystem.system = system;
          overlays = [
            (import rust-overlay)
            self.overlays.vilix
          ];
        }
      );
      gitRev = self.rev or self.dirtyRev or null;
    in
    {
      packages = eachSystem (system: {
        inherit (pkgsFor.${system}) vilix;
        /*
          The default vilix build. Uses the latest stable Rust toolchain, and unstable
          nixpkgs.

          The build inputs can be overridden with the following:

          packages.${system}.default.override { rustPlatform = newPlatform; };

          Overriding a derivation attribute can be done as well:

          packages.${system}.default.overrideAttrs { buildType = "debug"; };
        */
        default = self.packages.${system}.vilix;
      });
      checks = lib.mapAttrs (
        system: pkgs:
        let
          # Get the MSRV toolchain to build with by default.
          msrvToolchain = pkgs.pkgsBuildHost.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
          msrvPlatform = pkgs.makeRustPlatform {
            cargo = msrvToolchain;
            rustc = msrvToolchain;
          };
        in
        {
          vilix = self.packages.${system}.vilix.override {
            rustPlatform = msrvPlatform;
          };
        }
      ) pkgsFor;

      # Devshell behavior is preserved.
      devShells = lib.mapAttrs (system: pkgs: {
        default =
          let
            commonRustFlagsEnv = "-C link-arg=-fuse-ld=lld -C target-cpu=native --cfg tokio_unstable";
            platformRustFlagsEnv = lib.optionalString pkgs.stdenv.hostPlatform.isLinux "-Clink-arg=-Wl,--no-rosegment";
          in
          pkgs.mkShell {
            inputsFrom = [
              (self.checks.${system}.vilix.override {
                includeGrammarIf = _: false;
              }).unwrapped
            ];
            nativeBuildInputs =
              with pkgs;
              [
                lld
                cargo-flamegraph
                rust-bin.nightly.latest.rust-analyzer
                mdbook
              ]
              ++ (lib.optional (stdenv.isx86_64 && stdenv.hostPlatform.isLinux) cargo-tarpaulin)
              ++ (lib.optional stdenv.hostPlatform.isLinux lldb);
            shellHook = ''
              export RUST_BACKTRACE="1"
              export RUSTFLAGS="''${RUSTFLAGS:-""} ${commonRustFlagsEnv} ${platformRustFlagsEnv}"
            '';
          };
      }) pkgsFor;

      overlays = {
        vilix = final: prev: {
          vilix = final.callPackage ./default.nix { inherit gitRev; };
        };

        default = self.overlays.vilix;
      };
    };
  nixConfig = {
    extra-substituters = [ "https://helix.cachix.org" ];
    extra-trusted-public-keys = [ "helix.cachix.org-1:ejp9KQpR1FBI2onstMQ34yogDm4OgU2ru6lIwPvuCVs=" ];
  };
}
