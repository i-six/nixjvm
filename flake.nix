{
  description = "nixjvm — compile Minecraft Fabric mods written in Nix expression syntax";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      each = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = each (pkgs: {
        default = pkgs.rustPlatform.buildRustPackage {
          pname = "nixjvm";
          version = "0.2.0";
          src = self;
          cargoLock.lockFile = ./Cargo.lock;
          postInstall = ''
            cp -r ${self}/template $out/template
          '';
          meta = {
            description = "Nix-syntax to Fabric JVM mod compiler";
            license = pkgs.lib.licenses.mit;
            mainProgram = "nixjvm";
          };
        };
      });

      devShells = each (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [ rustc cargo rustfmt clippy jdk21 gradle git micro ];
          JAVA_HOME = pkgs.jdk21.home;
          shellHook = ''
            echo "nixjvm dev shell: $(rustc --version), $(java -version 2>&1 | head -n1)"
          '';
        };
      });
    };
}
