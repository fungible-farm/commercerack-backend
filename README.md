# commercerack-backend

Greenfield Rust headless commerce backend (Shopify-alternative). **Zero Perl**: the 2014–2017 CommerceRack
Perl/MySQL tree was removed; it stays readable in git history at commit `89969e0` (reference only, see
`port-map/05-perl-inventory.md` in the project files for the per-file keep/port/drop decisions).

- API, crates, tenancy, checkout flow: [docs/api.md](docs/api.md)
- Commands: `just -l` (local == CI)
- Storefront + e2e harness: [fungible-farm/anycommerce](https://github.com/fungible-farm/anycommerce) `frontend-v3`

License: MIT ([license.txt](license.txt)).
