//! Parsing and vendor-resolution tests (no device needed).

use core_adb::*;
use std::path::PathBuf;

#[test]
fn parses_devices_with_daemon_chatter() {
    // Real shape captured in Phase 0, including the daemon line and the
    // mDNS auto-connect serial.
    let out = "\
List of devices attached
* daemon not running; starting now at tcp:5037
* daemon started successfully
10.64.234.47:42345     device product:dm3qxeea model:SM_S918B device:dm3q transport_id:515
adb-R5CTC1HS3LZ-6c7Vcg._adb-tls-connect._tcp device product:dm3qxeea model:SM_S918B device:dm3q transport_id:503
R5CTC1HS3LZ            unauthorized usb:1-2 transport_id:9
";
    let devs = parse_devices(out);
    assert_eq!(devs.len(), 3);
    assert_eq!(devs[0].serial, "10.64.234.47:42345");
    assert_eq!(devs[0].model, "SM S918B");
    assert!(devs[0].is_wireless());
    assert!(devs[1].is_wireless());
    assert_eq!(devs[2].state, "unauthorized");
    assert!(!devs[2].is_wireless());
}

#[test]
fn vendor_resolution_never_falls_back() {
    // Empty candidate list -> hard error, never PATH/system.
    let err = resolve_adb_in(&[]).unwrap_err();
    assert!(matches!(err, AdbError::NotFound(_)));
    // Nonexistent paths -> same.
    let err = resolve_adb_in(&[PathBuf::from("/definitely/not/here/adb")]).unwrap_err();
    assert!(matches!(err, AdbError::NotFound(_)));
}

#[test]
fn vendor_resolution_finds_executable() {
    // The vendored Linux adb of this very project must resolve.
    let vendor = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../vendor/adb");
    let found = resolve_adb_in(std::slice::from_ref(&vendor)).unwrap();
    assert_eq!(found, vendor);
}
