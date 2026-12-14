# Store price list v2

These S-5 fixtures follow the Platform Prey Store entitlement amendment at
`98258f5768f2f2baa5c93de94879a2089e128a11`. The valid vector pairs with the
v1 valid vector and includes all three Prey offers with `purchasable: false`.
The invalid vectors cover the inherited v1 cases and invalid Prey offer
bindings. The overflow and duplicate cases also need semantic validation.

To export a pair for the default-off Game scope from the active catalogue,
run the following from the repository root with Python and `jsonschema`.
The output directory must be new.

```sh
python3 docs/contracts/fixtures/store-price-list-v2/export_pair.py \
  rulesets/economy/store/platform-catalogue.json /tmp/store-catalogues
```

The export copies v1 byte for byte and writes v2 in compact UTF-8, with the
same non-Prey rows and three disabled Prey rows. The reported SHA-256 values
are the respective catalogue revisions. This command prepares artifacts for
import. Platform owns paired activation. Use `--prey-purchasable` to produce
the paired artifacts for an explicitly selected Game and Platform scope.

The private Game capability is 742 (`oteryn.store.prey.v2`). Configure the
dedicated certificate and key, capability name, contract version 2, source
authority and world in `[platform.prey_store_v2]`. Sales require both
`peer_selected` and `sales_enabled`, each of which defaults to false.
Keep the dedicated credentials installed for paid delivery and recovery.

The Game client carries slot-ownership and delivery-decision evidence in
the `Oteryn-Store-Evidence` header on the same dedicated mTLS exchange as the
canonical body. The header objects are tagged `SLOT_OWNERSHIP` or
`DELIVERY_DECISION`. Platform must support this encoding and qualify the
restore fences before selecting the capability for a deployed scope. Game
holds unknown operations and new sales after a restore. Resumption requires
authoritative disposition or a qualified replacement fence that distinguishes
a fresh paid operation from a retry of an operation lost to the restore.

```sh
python3 docs/contracts/fixtures/store-price-list-v2/test_fixtures.py
```
