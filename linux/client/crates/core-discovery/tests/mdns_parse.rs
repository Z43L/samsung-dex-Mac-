//! mDNS wire-format tests: build a synthetic response packet for
//! `_adb-tls-connect._tcp` (the same shape the Galaxy S23 Ultra sent
//! live on 2026-12-02) and check the parser end to end.

use core_discovery::*;

fn build_response() -> Vec<u8> {
    // header: id=0, flags=0x8400 (response+AA), qd=0, an=3, ns=0, ar=1
    let mut msg = Vec::new();
    msg.extend_from_slice(&0u16.to_be_bytes());
    msg.extend_from_slice(&0x8400u16.to_be_bytes());
    msg.extend_from_slice(&0u16.to_be_bytes());
    msg.extend_from_slice(&3u16.to_be_bytes());
    msg.extend_from_slice(&0u16.to_be_bytes());
    msg.extend_from_slice(&1u16.to_be_bytes());

    // Answer 1: PTR _adb-tls-connect._tcp.local -> adb-TEST-1._adb-tls-connect._tcp.local
    let ptr_name_off = msg.len();
    msg.extend_from_slice(&encode_name(SERVICE_CONNECT));
    let instance = format!("adb-TEST-1.{SERVICE_CONNECT}");
    let mut ptr_rdata = encode_name(&instance);
    msg.extend_from_slice(&T_PTR.to_be_bytes());
    msg.extend_from_slice(&1u16.to_be_bytes());
    msg.extend_from_slice(&120u32.to_be_bytes());
    msg.extend_from_slice(&(ptr_rdata.len() as u16).to_be_bytes());
    let instance_off = msg.len();
    msg.append(&mut ptr_rdata);

    // Answer 2: SRV instance -> Android-2.local:42345 (name via compression pointer)
    msg.extend_from_slice(&[0xC0, (instance_off - 12) as u8]); // not a real pointer; replaced below
    msg.truncate(msg.len() - 2);
    // Simpler: write the full instance name again (no compression) —
    // decode handles both, and the live packet used compression which
    // is covered by decode_name unit behavior in ptr above.
    msg.extend_from_slice(&encode_name(&instance));
    let srv_target = encode_name("Android-2.local");
    let srv_rdlen = 6 + srv_target.len();
    msg.extend_from_slice(&T_SRV.to_be_bytes());
    msg.extend_from_slice(&1u16.to_be_bytes());
    msg.extend_from_slice(&120u32.to_be_bytes());
    msg.extend_from_slice(&(srv_rdlen as u16).to_be_bytes());
    msg.extend_from_slice(&0u16.to_be_bytes()); // priority
    msg.extend_from_slice(&0u16.to_be_bytes()); // weight
    msg.extend_from_slice(&42345u16.to_be_bytes()); // port
    msg.extend_from_slice(&srv_target);

    // Answer 3: TXT instance -> name=SM-S918B, v=1
    msg.extend_from_slice(&encode_name(&instance));
    let mut txt = Vec::new();
    for item in ["name=SM-S918B", "v=1"] {
        txt.push(item.len() as u8);
        txt.extend_from_slice(item.as_bytes());
    }
    msg.extend_from_slice(&T_TXT.to_be_bytes());
    msg.extend_from_slice(&1u16.to_be_bytes());
    msg.extend_from_slice(&120u32.to_be_bytes());
    msg.extend_from_slice(&(txt.len() as u16).to_be_bytes());
    msg.extend_from_slice(&txt);

    // Additional: A Android-2.local -> 10.64.234.47
    msg.extend_from_slice(&encode_name("Android-2.local"));
    msg.extend_from_slice(&T_A.to_be_bytes());
    msg.extend_from_slice(&1u16.to_be_bytes());
    msg.extend_from_slice(&120u32.to_be_bytes());
    msg.extend_from_slice(&4u16.to_be_bytes());
    msg.extend_from_slice(&[10, 64, 234, 47]);
    let _ = ptr_name_off;
    msg
}

#[test]
fn parses_phone_response_shape() {
    let records = parse_message(&build_response());
    assert_eq!(records.len(), 4);
    match &records[0].data {
        RecordData::Ptr(inst) => assert!(inst.starts_with("adb-TEST-1.")),
        other => panic!("expected PTR, got {other:?}"),
    }
    match &records[1].data {
        RecordData::Srv { host, port } => {
            assert_eq!(host, "Android-2.local");
            assert_eq!(*port, 42345);
        }
        other => panic!("expected SRV, got {other:?}"),
    }
    match &records[2].data {
        RecordData::Txt(txt) => assert_eq!(txt.get("name").map(String::as_str), Some("SM-S918B")),
        other => panic!("expected TXT, got {other:?}"),
    }
    match &records[3].data {
        RecordData::A(ip) => assert_eq!(ip.to_string(), "10.64.234.47"),
        other => panic!("expected A, got {other:?}"),
    }
}

#[test]
fn query_shape() {
    let q = build_query(SERVICE_PAIRING, T_PTR);
    assert_eq!(&q[0..2], &[0, 0]); // id
    assert_eq!(&q[4..6], &[0, 1]); // qd=1
    assert!(q.ends_with(&[0, 12, 0x80, 0x01])); // PTR + QU|IN
}

#[test]
fn decode_name_compression() {
    // "local" label at offset 12, then a name that points back to it.
    let mut msg = vec![0u8; 12];
    msg.extend_from_slice(&encode_name("example.local"));
    // name at 18: "www" + pointer to offset 12+8=20 ("local")
    let start = msg.len();
    msg.extend_from_slice(&[3, b'w', b'w', b'w', 0xC0, 20]);
    let (name, next) = decode_name(&msg, start).unwrap();
    assert_eq!(name, "www.local");
    assert_eq!(next, start + 6);
}
