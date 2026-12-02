# brahma-sync (vendored)

NOTICE: vendored on 2026-12-02 from Samriddhi's `brahma-sync` crate (same
author, MIT, see `LICENSE`). The source folder is not a git repository, so
this is a plain copy. Changes from the original are listed below.

A Rust client for Brahma sync: the same end-to-end encrypted protocol as
brahma_core (Dart). Keys come from Argon2id and HKDF; each change is sealed
with XChaCha20-Poly1305. It keeps hybrid logical clocks, an outbox with
numbered batches, a cursor per device, pairing links and moved-server
links. The server only ever sees ciphertext.

Sachiva syncs every record with it, one account table per kind of record
(`sachiva_task`, `sachiva_clinic_slot`, …, plus `sachiva_device` for device
names and `sachiva_meta` for the oldest Sachiva that may sync; see
`app/src-tauri/src/sync/bridge.rs`), and writes the shared table
`bridge_work_log`, the work-log message that Udyoga and Vidya read (see
`docs/work-log-bridge.md`).

## Tests

    cargo test -p brahma-sync

`tests/vectors.rs` checks the cross-language vectors (offline). `tests/live.rs`
runs against a local Brahma server (Node 24+) and is ignored by default:

    BRAHMA_SERVER_TS=<path to brahma/server/src/home.ts> \
      cargo test -p brahma-sync --test live -- --ignored

Sachiva's own live tests (two devices, pairing, and the first-sync timing
with about 5,000 records) run the same way:

    BRAHMA_SERVER_TS=<path to brahma/server/src/home.ts> \
      cargo test -p sachiva --lib live -- --ignored --nocapture

An application firewall may hold the loopback connections of freshly built
test binaries; allow the workspace's `target/` folder for the test run.

## Changes from the original

- `rustfmt.toml` added (the original's workspace default style), so the
  Sachiva workspace's wider formatting does not rewrite this crate.
- `LICENSE` copied from the original workspace root.
- `README.md` (this file) added.
- `Account::pairing_finished` and `Account::cancel_pairing` added, the same
  as brahma_core's `pairingFinished` and `cancelPairing`, so the approving
  device can tell when the new one is in, and Deny or Cancel withdraws the
  code at once.
