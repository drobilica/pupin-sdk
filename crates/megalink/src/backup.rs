//! Verified Sub-GHz library snapshots over the existing authenticated link.
use super::{Body, EngineCall, Link, describe};
use pupin_engine::api::{
    files::Answer,
    subghz::{self as api, Op, Reply},
};
use sha2::{Digest, Sha256};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::{fs, io::Write, path::Path, time::Duration};

pub fn export(link: &mut Link, path: &Path) -> Result<(), String> {
    let report = snapshot(path, |op| ask(link, op))?;
    println!("{report}");
    Ok(())
}

fn ask(link: &mut Link, op: Op) -> Result<Reply, String> {
    let control = api::needs_control(&api::call(op.clone()));
    let request = EngineCall {
        engine: api::NAME.into(),
        data: api::call(op),
        control,
    };
    match link.ask(Body::EngineCall(request), Duration::from_secs(20))? {
        Body::EngineReply(reply) => {
            api::decode_reply(&reply.data).ok_or_else(|| "Unreadable Sub-GHz reply".into())
        }
        other => Err(describe(&other)),
    }
}

pub fn restore(link: &mut Link, path: &Path, preview: bool) -> Result<(), String> {
    let items = load(path)?;
    let count = apply(items, preview, |op| ask(link, op))?;
    println!(
        "{count} missing items. {}",
        if preview {
            "Preview only."
        } else {
            "Restored and verified."
        }
    );
    Ok(())
}

fn manifest(files: &mut [String]) -> String {
    files.sort();
    files.concat()
}

fn checksum(name: &str, data: &str) -> String {
    format!("{:x}  {name}\n", Sha256::digest(data.as_bytes()))
}

fn validate_name(name: &str) -> Result<(), String> {
    if matches!(name, "" | "." | "..")
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
    {
        return Err("Unsafe library filename".into());
    }
    Ok(())
}

/// Read the snapshot using the same checks as restore, without opening a device link.
pub fn verify(path: &Path) -> Result<String, String> {
    let items = load(path)?;
    let maps = items.iter().filter(|i| i.remote).count();
    let notes = items.iter().filter(|i| i.annotation.is_some()).count();
    let signals = items.len() - maps - notes;
    Ok(format!(
        "Snapshot checksums and counts OK. {signals} signals, {maps} remote maps, {notes} annotations."
    ))
}

fn load(path: &Path) -> Result<Vec<api::Restore>, String> {
    let io = |e: std::io::Error| e.to_string();
    if !path.symlink_metadata().map_err(io)?.is_dir() {
        return Err("Expected a snapshot directory".into());
    }
    if !path.join("SUMMARY.txt").is_file() {
        return Err("Incomplete snapshot".into());
    }
    let mut hashes = vec![];
    let mut items = vec![];
    for (folder, ext) in [
        ("subghz", "sub"),
        ("metadata", "txt"),
        ("subghz_remote", "txt"),
    ] {
        let dir = path.join(folder);
        if !dir.symlink_metadata().map_err(io)?.is_dir() {
            return Err("Invalid folder".into());
        }
        for entry in fs::read_dir(dir).map_err(io)? {
            let p = entry.map_err(io)?.path();
            if !p.symlink_metadata().map_err(io)?.is_file()
                || p.extension().and_then(|s| s.to_str()) != Some(ext)
            {
                return Err("Invalid snapshot entry".into());
            }
            let name = p
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or("Invalid filename")?
                .to_string();
            validate_name(&name)?;
            let mut item = api::Restore {
                name: name.clone(),
                remote: folder == "subghz_remote",
                ..Default::default()
            };
            let data = fs::read_to_string(p).map_err(io)?;
            if data.trim().is_empty() {
                return Err(format!("Empty entry in {folder}"));
            }
            hashes.push(checksum(&format!("{folder}/{name}.{ext}"), &data));
            if folder == "metadata" {
                let (fav, note) = data
                    .strip_prefix("Favorite: ")
                    .and_then(|s| s.strip_suffix('\n'))
                    .and_then(|s| s.split_once("\nNote: "))
                    .ok_or("Invalid metadata")?;
                item.annotation = Some(api::Annotation {
                    name,
                    note: note.into(),
                    favorite: fav.parse().map_err(|_| "Invalid favorite")?,
                });
            } else {
                item.text = data;
            }
            items.push(item);
        }
    }
    let names: std::collections::HashSet<_> = items
        .iter()
        .filter(|i| !i.remote && i.annotation.is_none())
        .map(|i| i.name.as_str())
        .collect();
    if items
        .iter()
        .any(|i| i.annotation.is_some() && !names.contains(i.name.as_str()))
    {
        return Err("Annotation has no corresponding signal".into());
    }
    let signals = names.len();
    let maps = items.iter().filter(|i| i.remote).count();
    let summary = path.join("SUMMARY.txt");
    if !summary.symlink_metadata().map_err(io)?.is_file()
        || fs::read_to_string(summary).map_err(io)?
            != format!(
                "Verified {signals} signals and {maps} remote maps. Missing button references: 0.\n"
            )
    {
        return Err("Snapshot summary does not match contents".into());
    }
    let sums = path.join("SHA256SUMS");
    if !sums.symlink_metadata().map_err(io)?.is_file()
        || fs::read_to_string(sums).map_err(io)? != manifest(&mut hashes)
    {
        return Err("Snapshot checksum mismatch".into());
    }
    Ok(items)
}

fn apply(
    items: Vec<api::Restore>,
    preview: bool,
    mut call: impl FnMut(Op) -> Result<Reply, String>,
) -> Result<usize, String> {
    let rev = |r: &Reply| {
        r.state
            .as_ref()
            .map(|s| s.library_revision)
            .filter(|n| *n != 0)
            .ok_or("Missing revision")
    };
    let mut version = rev(&call(Op::Get(api::Get {}))?)?;
    let mut signals = std::collections::BTreeSet::new();
    let mut plan = vec![];
    for mut item in items {
        item.revision = version;
        item.preview = true;
        let r = call(Op::Restore(item.clone()))?;
        if rev(&r)? != version {
            return Err("Library changed".into());
        }
        if item.remote {
            if r.remote
                .as_ref()
                .ok_or("Missing map")?
                .slots
                .iter()
                .any(|s| !signals.contains(&s.signal))
            {
                return Err("Missing button reference".into());
            }
        } else if item.annotation.is_some() {
            if !signals.contains(&item.name) {
                return Err("Orphan metadata".into());
            }
        } else {
            signals.insert(item.name.clone());
        }
        match text(r)?.as_str() {
            "same" => {}
            "missing" => plan.push(item),
            _ => return Err("Invalid preview".into()),
        }
    }
    let count = plan.len();
    if !preview {
        for mut item in plan {
            item.preview = false;
            item.revision = version;
            let r = call(Op::Restore(item.clone()))?;
            if rev(&r)? != version + 1 || text(r)? != "created" {
                return Err("Restore interrupted. Preview again.".into());
            }
            version += 1;
            item.preview = true;
            item.revision = version;
            let check = call(Op::Restore(item))?;
            if rev(&check)? != version || text(check)? != "same" {
                return Err("Read-back failed".into());
            }
        }
    }
    Ok(count)
}

fn directory(path: &Path) -> Result<(), String> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    builder.mode(0o700);
    builder
        .create(path)
        .map_err(|e| format!("Cannot create new backup directory: {e}"))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let mut file = opts.open(path).map_err(|e| e.to_string())?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| e.to_string())?;
    if fs::read(path).map_err(|e| e.to_string())? != bytes {
        return Err("Read-back mismatch".into());
    }
    Ok(())
}

fn text(reply: Reply) -> Result<String, String> {
    match reply.answer {
        Some(Answer::Text(body)) => Ok(body),
        _ => Err("Missing file data".into()),
    }
}

fn snapshot(
    path: &Path,
    mut read: impl FnMut(Op) -> Result<Reply, String>,
) -> Result<String, String> {
    let start = read(Op::Get(api::Get {}))?
        .state
        .ok_or("Missing radio state")?
        .library_revision;
    if start == 0 {
        return Err("The radio did not report a library revision".into());
    }
    let mut request = |op| {
        let reply = read(op)?;
        if reply.state.as_ref().map(|s| s.library_revision) != Some(start) {
            return Err("Library changed during backup. Retry in a new directory.".to_string());
        }
        Ok(reply)
    };
    directory(path)?;
    let mut save = || -> Result<String, String> {
        let mut signals = std::collections::BTreeSet::new();
        let mut hashes = vec![];
        let mut maps = 0;
        let mut missing = 0;
        let notes = path.join("metadata");
        directory(&notes)?;
        for remotes in [false, true] {
            let folder = path.join(if remotes { "subghz_remote" } else { "subghz" });
            directory(&folder)?;
            let Some(Answer::Names(list)) = request(Op::List(api::List { remotes }))?.answer else {
                return Err("Bad library list".into());
            };
            for name in list.names {
                validate_name(&name)?;
                let show = Op::Show(api::Show {
                    name: name.clone(),
                    remotes,
                    details_only: false,
                });
                let reply = request(show.clone())?;
                if remotes {
                    let map = reply.remote.as_ref().ok_or("Missing remote details")?;
                    missing += map
                        .slots
                        .iter()
                        .filter(|s| !signals.contains(&s.signal))
                        .count();
                    maps += 1;
                } else {
                    signals.insert(name.clone());
                    let info = request(Op::History(api::History {
                        name: name.clone(),
                        ..Default::default()
                    }))?;
                    if let Some(annotation) = info.annotation {
                        let note = format!(
                            "Favorite: {}\nNote: {}\n",
                            annotation.favorite, annotation.note
                        );
                        hashes.push(checksum(&format!("metadata/{name}.txt"), &note));
                        write(&notes.join(format!("{name}.txt")), note.as_bytes())?;
                    }
                }
                let data = text(reply)?;
                if data.trim().is_empty() || data != text(request(show)?)? {
                    return Err("File changed or empty".into());
                }
                let ext = if remotes { "txt" } else { "sub" };
                hashes.push(checksum(
                    &format!(
                        "{}/{name}.{ext}",
                        if remotes { "subghz_remote" } else { "subghz" }
                    ),
                    &data,
                ));
                write(&folder.join(format!("{name}.{ext}")), data.as_bytes())?;
            }
        }
        request(Op::Get(api::Get {}))?;
        if missing > 0 {
            return Err(format!(
                "Saved {} signals and {maps} maps, but {missing} button references are missing",
                signals.len()
            ));
        }
        let report = format!(
            "Verified {} signals and {maps} remote maps. Missing button references: {missing}.",
            signals.len()
        );
        write(&path.join("SHA256SUMS"), manifest(&mut hashes).as_bytes())?;
        write(&path.join("SUMMARY.txt"), format!("{report}\n").as_bytes())?;
        Ok(report)
    };
    save().map_err(|e| format!("Incomplete backup (no files overwritten): {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pupin_engine::api::files::Names;
    fn fake(op: Op) -> Result<Reply, String> {
        let mut r = Reply {
            state: Some(api::State {
                library_revision: 3,
                ..Default::default()
            }),
            ..Default::default()
        };
        r.answer = match op {
            Op::Get(_) => None,
            Op::List(l) => Some(Answer::Names(Names {
                names: vec![if l.remotes { "Living room" } else { "lamp" }.into()],
            })),
            Op::Show(s) => {
                if s.remotes {
                    r.remote = Some(api::Remote {
                        slots: vec![api::Slot {
                            signal: "lamp".into(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    });
                }
                Some(Answer::Text("sample\n".into()))
            }
            Op::History(_) => {
                r.annotation = Some(api::Annotation {
                    note: "desk".into(),
                    favorite: true,
                    ..Default::default()
                });
                None
            }
            _ => panic!("write attempted"),
        };
        Ok(r)
    }
    #[test]
    fn offline_verification_detects_damage_without_rewriting_files() {
        let dir = std::env::temp_dir().join(format!("pupin-offline-{}", std::process::id()));
        snapshot(&dir, fake).unwrap();
        assert!(
            verify(&dir)
                .unwrap()
                .contains("1 signals, 1 remote maps, 1 annotations")
        );
        let file = dir.join("subghz/lamp.sub");
        fs::write(&file, b"damaged").unwrap();
        assert_eq!(verify(&dir).unwrap_err(), "Snapshot checksum mismatch");
        assert_eq!(fs::read(&file).unwrap(), b"damaged");
        fs::write(&file, b"").unwrap();
        assert!(verify(&dir).unwrap_err().contains("Empty entry"));
        fs::remove_file(&file).unwrap();
        assert!(verify(&dir).unwrap_err().contains("Annotation"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("../metadata/lamp.txt", &file).unwrap();
            assert!(verify(&dir).unwrap_err().contains("Invalid snapshot entry"));
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn verifies_backup_and_rejects_races_and_bad_paths() {
        let dir = std::env::temp_dir().join(format!(
            "pupin-backup-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        assert!(snapshot(&dir, fake).unwrap().contains("references: 0"));
        assert_eq!(fs::read(dir.join("subghz/lamp.sub")).unwrap(), b"sample\n");
        assert!(dir.join("subghz_remote/Living room.txt").exists());
        assert!(
            fs::read_to_string(dir.join("metadata/lamp.txt"))
                .unwrap()
                .contains("desk")
        );
        let items = load(&dir).unwrap();
        assert_eq!(items.len(), 3);
        let mut revision = 9;
        let mut restored = vec![];
        let mut mock = |op: Op| {
            let mut reply = Reply::default();
            if let Op::Restore(item) = op {
                assert_eq!(item.revision, revision);
                let key = (item.name.clone(), item.remote, item.annotation.is_some());
                let status = if item.preview {
                    if restored.contains(&key) {
                        "same"
                    } else {
                        "missing"
                    }
                } else {
                    restored.push(key);
                    revision += 1;
                    "created"
                };
                reply.answer = Some(Answer::Text(status.into()));
                if item.remote {
                    reply.remote = Some(api::Remote {
                        slots: vec![api::Slot {
                            signal: "lamp".into(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    });
                }
            }
            reply.state = Some(api::State {
                library_revision: revision,
                ..Default::default()
            });
            Ok(reply)
        };
        assert_eq!(apply(items.clone(), true, &mut mock), Ok(3));
        assert_eq!(apply(items.clone(), false, &mut mock), Ok(3));
        assert_eq!(apply(items, false, &mut mock), Ok(0));
        assert!(snapshot(&dir, fake).is_err());
        fs::remove_file(dir.join("metadata/lamp.txt")).unwrap();
        assert!(load(&dir).is_err());
        for scenario in 0..5 {
            let dest = dir.join(scenario.to_string());
            let mut calls = 0;
            assert!(
                snapshot(&dest, |op| {
                    calls += 1;
                    let mut reply = fake(op)?;
                    if scenario == 3
                        && let Some(map) = &mut reply.remote
                    {
                        map.slots[0].signal = "missing".into();
                    }
                    if scenario == 4 {
                        reply.state.as_mut().unwrap().library_revision = 0;
                    }
                    if scenario == 0 && calls == 2 {
                        reply.state.as_mut().unwrap().library_revision += 1;
                    }
                    if scenario == 1
                        && let Some(Answer::Names(list)) = &mut reply.answer
                    {
                        list.names[0] = "../escape".into();
                    }
                    if scenario == 2 && calls == 5 {
                        reply.answer = Some(Answer::Text("other".into()));
                    }
                    Ok(reply)
                })
                .is_err()
            );
            assert!(!dest.join("SUMMARY.txt").exists());
        }
        assert!(!dir.join("escape.sub").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
