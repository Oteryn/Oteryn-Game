# E09 mail regressions

- `crates/gameplay/durability/src/durability/mail.rs:185` — An unaddressed parcel returned `UnknownRecipient`. MAIL-0 §7 requires `NoAddress` with unchanged custody. Fixed in `b5697508fa35306c76a09b8bf4014be0ee9484fc` using the existing `MailOutcome::NoAddress` wire value.
