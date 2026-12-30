#![cfg(feature = "cli")]
mod common;
use common::*;
use re_sound::container::{Endian::Little as LE, Key, Package, Table};
use serde_json::Value;
use std::{
    fs,
    io::Cursor,
    path::Path,
    process::{Command, Output},
};
fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_re-sound"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}
fn json(dir: &Path, args: &[&str]) -> Value {
    let mut flags = vec!["--json"];
    flags.extend(args);
    let result = run(dir, &flags);
    assert!(result.status.success(), "{args:?}: {result:?}");
    serde_json::from_slice(&result.stdout).unwrap()
}
#[test]
fn lazy_queries_trace_and_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let mut bad = sound(42, 0, 12);
    bad.truncate(35);
    let mut action = vec![2, 0, 0, 0, 3, 4, 3, 0, 0, 0, 0, 0, 0, 0];
    action.extend([0; 8]);
    let bank = bank(
        LE,
        145,
        Some(b"old"),
        &[
            (4, &[1, 0, 0, 0, 1, 2, 0, 0, 0]),
            (3, &action),
            (2, &sound(3, 0, 3)),
            (2, &bad),
        ],
    );
    fs::write(d.join("a"), &bank).unwrap();
    assert_eq!(json(d, &["info", "a"])["files"][0]["objects"], 4);
    assert_eq!(
        json(d, &["media", "a", "--id", "7"])["media"][0]["media"]["len"],
        3
    );
    let events = json(d, &["events", "a", "--media", "7", "--id", "1"]);
    assert_eq!(events["events"][0]["sound_id"], 3);
    assert_eq!(events["events"][0]["loops"], Value::Null);
    assert!(events["events"][0].get("loops").is_some());
    assert_eq!(events["events"][0]["locations"][0]["path"], "a");
    assert_eq!(
        json(d, &["objects", "a", "--kind", "2"])["objects"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let trace = json(d, &["object", "a", "42", "--trace"]);
    assert_eq!(trace["gap"]["id"], 42);
    assert_eq!(trace["gap"]["offset"], 35);
    assert_eq!(
        trace["gap"]["file_offset"].as_u64().unwrap(),
        trace["object"]["offset"].as_u64().unwrap() + 35
    );
    let output = run(d, &["object", "a", "42", "--trace"]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("AkMediaInformation/sourceID Id [07, 00, 00, 00] 7")
            && text.contains("STOP")
            && text.contains("remaining")
    );
    fs::write(d.join("edits"),r#"[{"object":3,"edits":[{"op":"set_loop","count":2},{"op":"set_prop","prop":"Volume","value":-6}]}]"#).unwrap();
    json(d, &["edit", "a", "--edits", "edits", "--out", "edited"]);
    assert_eq!(json(d, &["events", "edited/a"])["events"][0]["loops"], 2);
    let obj = json(d, &["object", "edited/a", "3", "--trace"]);
    let trace = obj["trace"].as_array().unwrap();
    assert!(trace.iter().any(
        |item| item["path"].as_str().unwrap().ends_with("pProps/1/pID") && item["display"] == "58"
    ));
    assert!(
        trace
            .windows(2)
            .all(|pair| pair[1]["offset"].as_u64().unwrap()
                == pair[0]["offset"].as_u64().unwrap()
                    + pair[0]["raw"].as_array().unwrap().len() as u64)
    );
    assert_eq!(fs::read(d.join("a")).unwrap(), bank);
}
#[test]
fn package_export_replace_and_new_index() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let mut p = Package::open(Cursor::new(package(LE))).unwrap();
    p.add(
        Key {
            table: Table::Bank,
            id: 9,
            language: 2,
        },
        16,
        bank(LE, 145, Some(b"abc"), &[(2, &sound(42, 1, 3))]).into(),
    )
    .unwrap();
    p.add_media(7, 2, vec![8; 32].into()).unwrap();
    let mut data = vec![];
    p.pack(&mut data).unwrap();
    fs::write(d.join("a"), &data).unwrap();
    fs::write(d.join("w"), [4; 12]).unwrap();
    for command in ["info", "events", "media"] {
        assert!(
            json(d, &[command, "a"])["problems"][0]
                .as_str()
                .unwrap()
                .contains("1 nested bank")
        );
    }
    let wrong = run(
        d,
        &["replace", "a", "--media", "7=w", "--out", "wrong", "--json"],
    );
    assert!(!wrong.status.success());
    assert!(
        String::from_utf8(wrong.stdout)
            .unwrap()
            .contains("languages [2]")
    );
    let report = json(d, &["replace", "a", "--media", "7:2=w", "--out", "out"]);
    assert!(
        report["reports"][0]["problems"][0]
            .as_str()
            .unwrap()
            .contains("1 nested bank")
    );
    json(d, &["extract", "out/a", "--out", "audio", "--id", "7"]);
    assert_eq!(fs::read(d.join("audio/7_2.wem")).unwrap(), [4; 12]);
    json(d, &["index", "out/a", "--out", "header"]);
    assert!(
        fs::read(d.join("out/a"))
            .unwrap()
            .starts_with(&fs::read(d.join("header")).unwrap())
    );
    let err = run(d, &["index", "a", "--out", "a", "--json"]);
    assert!(!err.status.success());
    assert!(serde_json::from_slice::<Value>(&err.stdout).unwrap()["error"]["code"].is_string());
    assert_eq!(fs::read(d.join("a")).unwrap(), data);
}
#[test]
fn wem_commands_do_not_clobber() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::write(d.join("in"), vorbis()).unwrap();
    json(d, &["wem", "fix", "in", "out", "--loop", "100:850"]);
    assert_eq!(
        json(d, &["wem", "info", "out"])["files"][0]["info"]["loop_points"][1],
        850
    );
    assert!(!run(d, &["wem", "fix", "in", "in"]).status.success());
    assert_eq!(fs::read(d.join("in")).unwrap(), vorbis());
    assert!(
        !run(d, &["wem", "fix", "in", "bad", "--loop", "999:1"])
            .status
            .success()
    );
    assert!(!d.join("bad").exists())
}

#[test]
fn manifest_failure_does_not_publish_a_conflicting_payload_or_block_other_ids() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let mut broken = bank(LE, 145, None, &[]);
    let rows = [7u32, 0, 3, 9, 3, 2]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    chunk(&mut broken, LE, b"DIDX", &rows);
    chunk(&mut broken, LE, b"DATA", b"abc");
    fs::write(d.join("broken"), broken).unwrap();
    let mut p = Package::open(Cursor::new(package(LE))).unwrap();
    p.add_media(7, 0, vec![1; 3].into()).unwrap();
    p.add_media(8, 2, vec![2; 3].into()).unwrap();
    let mut data = vec![];
    p.pack(&mut data).unwrap();
    fs::write(d.join("p"), data).unwrap();
    fs::create_dir(d.join("batch")).unwrap();
    fs::write(d.join("batch/new.wem"), [4; 10]).unwrap();
    fs::write(
        d.join("batch/list.json"),
        r#"[{"id":7,"wem":"new.wem"},{"id":8,"language":2,"wem":"new.wem"}]"#,
    )
    .unwrap();
    let output = run(
        d,
        &[
            "--json",
            "replace",
            "p",
            "broken",
            "--manifest",
            "batch/list.json",
            "--out",
            "out",
        ],
    );
    assert!(!output.status.success());
    let v: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(v["error"]["code"], "partial");
    assert!(
        v["reports"][0]["error"]
            .as_str()
            .unwrap()
            .contains("invalid DIDX")
    );
    assert!(!d.join("out/broken").exists());
    json(d, &["extract", "out/p", "--out", "saved"]);
    assert_eq!(fs::read(d.join("saved/7_0.wem")).unwrap(), [1; 3]);
    assert_eq!(fs::read(d.join("saved/8_2.wem")).unwrap(), [4; 10]);
}

#[test]
fn wwise_opus_duration_uses_decoded_frames_not_packet_count_or_source_rate() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let mut fmt = [0; 36];
    fmt[..8].copy_from_slice(&[0x41, 0x30, 2, 0, 0x44, 0xac, 0, 0]);
    fmt[16] = 16;
    fmt[24..28].copy_from_slice(&72000u32.to_le_bytes());
    fmt[28] = 75;
    fmt[34] = 1;
    let mut wem = b"RIFF\0\0\0\0WAVE".to_vec();
    chunk(&mut wem, LE, b"fmt ", &fmt);
    chunk(&mut wem, LE, b"seek", &[0; 150]);
    chunk(&mut wem, LE, b"data", &[]);
    let size = (wem.len() - 8) as u32;
    wem[4..8].copy_from_slice(&size.to_le_bytes());
    fs::write(d.join("opus"), wem).unwrap();
    let info = &json(d, &["wem", "info", "opus"])["files"][0]["info"];
    assert_eq!(info["samples"], 72000);
    assert_eq!(info["duration_ms"], 1500.0);
}

#[test]
fn language_mismatch_rejects_the_whole_item_before_touching_the_bank() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::write(d.join("bank"), bank(LE, 145, Some(b"old"), &[])).unwrap();
    let mut p = Package::open(Cursor::new(package(LE))).unwrap();
    p.add_media(7, 3, vec![1; 8].into()).unwrap();
    p.add_media(8, 0, vec![2; 8].into()).unwrap();
    let mut data = vec![];
    p.pack(&mut data).unwrap();
    fs::write(d.join("p"), data).unwrap();
    fs::write(d.join("w"), b"new").unwrap();
    let output = run(
        d,
        &[
            "--json", "replace", "bank", "p", "--media", "7=w", "--media", "8=w", "--out", "out",
        ],
    );
    assert!(!output.status.success());
    let v: Value = serde_json::from_slice(&output.stdout).unwrap();
    let rows = &v["reports"];
    assert_eq!(rows[0]["id"], 7);
    assert_eq!(rows[0]["language"], 0);
    assert!(rows[0]["error"].as_str().unwrap().contains("languages [3]"));
    assert_eq!(rows[1]["id"], 8);
    assert_eq!(rows[1]["language"], 0);
    assert!(!d.join("out/bank").exists());
    json(d, &["extract", "out/p", "--out", "saved"]);
    assert_eq!(fs::read(d.join("saved/7_3.wem")).unwrap(), [1; 8]);
    assert_eq!(fs::read(d.join("saved/8_0.wem")).unwrap(), b"new");
}

#[test]
fn multiple_languages_require_independent_payloads_and_duplicates_warn() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::write(d.join("bank"), bank(LE, 145, Some(b"old"), &[])).unwrap();
    let mut p = Package::open(Cursor::new(package(LE))).unwrap();
    for lang in [1, 2] {
        p.add_media(7, lang, vec![1; 8].into()).unwrap();
    }
    let mut data = vec![];
    p.pack(&mut data).unwrap();
    fs::write(d.join("p"), data).unwrap();
    fs::write(d.join("x"), b"first").unwrap();
    fs::write(d.join("y"), b"second").unwrap();
    let output = run(
        d,
        &[
            "--json", "replace", "bank", "p", "--media", "7:1=x", "--media", "7:2=y", "--out",
            "conflict",
        ],
    );
    assert!(!output.status.success());
    let v: Value = serde_json::from_slice(&output.stdout).unwrap();
    for i in 0..2 {
        assert_eq!(v["reports"][i]["language"], i + 1);
        assert!(
            v["reports"][i]["error"]
                .as_str()
                .unwrap()
                .contains("multiple languages")
        );
    }
    assert!(!d.join("conflict").exists());
    let v = json(
        d,
        &[
            "replace", "p", "--media", "7:1=x", "--media", "7:2=y", "--media", "7:2=x", "--out",
            "out",
        ],
    );
    assert!(
        v["reports"][1]["problems"][0]
            .as_str()
            .unwrap()
            .contains("overwritten by request 3")
    );
    assert_eq!(v["reports"][2]["language"], 2);
    json(d, &["extract", "out/p", "--out", "saved"]);
    assert_eq!(fs::read(d.join("saved/7_2.wem")).unwrap(), b"first");
}
