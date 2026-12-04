{
  description = "The tools of Hephaestium's development and CI that must not drift from production";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "aarch64-darwin"
        "x86_64-darwin"
        "aarch64-linux"
        "x86_64-linux"
      ];
      each = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      # The one place the major version of Postgres is written. It is production's, and the
      # deploy fails when the database it meets has another.
      packages = each (pkgs: {
        postgres = pkgs.postgresql_18;
      });

      devShells = each (pkgs: {
        default = pkgs.mkShell {
          packages = [ self.packages.${pkgs.stdenv.hostPlatform.system}.postgres ];
          # The runtime starts the runs' databases from these programs, and the tests theirs.
          shellHook = ''
            export HEPH_POSTGRES_BIN=${self.packages.${pkgs.stdenv.hostPlatform.system}.postgres}/bin
          '';
        };
      });
    };
}
