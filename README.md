# commercerack-backend

Greenfield Rust headless commerce backend (Shopify-alternative). **Zero Perl**: the 2014–2017 CommerceRack
Perl/MySQL tree was removed; it stays readable in git history at commit `89969e0` (reference only, see
`port-map/05-perl-inventory.md` in the project files for the per-file keep/port/drop decisions).

- API, crates, tenancy, checkout flow: [docs/api.md](docs/api.md)
- Deploy (devops runbook): [docs/deploy.md](docs/deploy.md)
- Godot / Capacitor clients: [docs/godot-client.md](docs/godot-client.md), example `examples/godot-shop`
- App4.Dog free toy, pay shipping & handling: [docs/app4dog-giveaway.md](docs/app4dog-giveaway.md)
- Commands: `just -l` (local == CI)
- Storefront + e2e harness: [fungible-farm/anycommerce](https://github.com/fungible-farm/anycommerce) `frontend-v3`

License: MIT ([license.txt](license.txt)).
