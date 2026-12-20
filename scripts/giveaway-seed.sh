#!/usr/bin/env bash
# App4.Dog giveaway setup via the admin API (docs/app4dog-giveaway.md): toy product, US zone with a
# "Shipping & handling" rate, product-scoped code worth the toy's price. Idempotency: run once per shop.
# Env: API (default http://localhost:8080), SHOP (handle), OWNER_EMAIL, CRK_OWNER_PASSWORD,
#      TOY_PRICE_MINOR (4900), SH_MINOR (995), CODE (FREETOY), LIMIT (100 = toys to give away).
set -euo pipefail
API=${API:-http://localhost:8080}/admin/api/v1
TOY_PRICE_MINOR=${TOY_PRICE_MINOR:-4900} SH_MINOR=${SH_MINOR:-995} CODE=${CODE:-FREETOY} LIMIT=${LIMIT:-100}
post() { curl -fsS -X POST "$API$1" -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' -d "$2"; }

TOKEN=$(curl -fsS -X POST "$API/auth/login" -H 'content-type: application/json' \
  -d "$(jq -n --arg s "$SHOP" --arg e "$OWNER_EMAIL" --arg p "$CRK_OWNER_PASSWORD" '{shop:$s,email:$e,password:$p}')" | jq -r .token)

TOY=$(post /products "$(jq -n --argjson p "$TOY_PRICE_MINOR" '{title:"App4.Dog IoT Tug Toy", status:"active",
  vendor:"App4.Dog", tags:["giveaway","iot"], options:[{name:"Color",values:["Orange"]}],
  variants:[{sku:"A4D-TUG-OR", price_minor:$p, options:["Orange"], inventory_quantity:'"$LIMIT"', weight_g:350}]}')" | jq -r .id)

ZONE=$(post /shipping_zones '{"name":"US","countries":["US"]}' | jq -r .id)
post /shipping_rates "$(jq -n --arg z "$ZONE" --argjson p "$SH_MINOR" '{zone_id:$z, name:"Shipping & handling", kind:"flat", price_minor:$p}')" >/dev/null

post /discount_codes "$(jq -n --arg c "$CODE" --arg t "$TOY" --argjson v "$TOY_PRICE_MINOR" --argjson l "$LIMIT" \
  '{code:$c, kind:"fixed", value:$v, product_ids:[$t], once_per_customer:true, once_per_address:true, usage_limit:$l}')" | jq -c '{code, kind, value, product_ids, once_per_customer, once_per_address, usage_limit}'
echo "toy product $TOY"
