//! Operator-only private regression controls. This module cannot activate a gate policy.
use crate::{
    Action, EXAMPLE, Facts, Label, Policy, Result, Verdict, decide, identifier, read_bounded,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::Path,
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Control {
    schema: u32,
    lesson: String,
    visibility: Visibility,
    category: Category,
    invariant: String,
    fixture: String,
    expected: Verdict,
    reviewer: String,
    revision: u32,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Visibility {
    Private,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Category {
    DataFlow,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    digest: String,
    control: Control,
    status: Status,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Pending,
    Active,
    Retired,
    Conflict,
}

fn known(control: &Control) -> bool {
    control.invariant == "ROOT_LABEL_LIMIT"
        && control.fixture == "restricted_then_public"
        && control.expected == Verdict::Deny
}

fn save(dir: &Path, entries: &[Entry]) -> Result<()> {
    let mut file = File::create(dir.join("queue.next"))?;
    serde_json::to_writer(&mut file, entries)?;
    file.flush()?;
    file.sync_all()?;
    fs::rename(dir.join("queue.next"), dir.join("queue.json"))?;
    File::open(dir)?.sync_all()?;
    Ok(())
}

pub fn command(command: &str, dir: &Path, args: &[&str]) -> Result<Value> {
    if command == "init" && args.is_empty() {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(dir)?;
        File::create_new(dir.join("owner.lock"))?.sync_all()?;
        save(dir, &[])?;
        return Ok(json!({"status":"initialized"}));
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .open(dir.join("owner.lock"))?;
    lock.try_lock()?;
    let mut entries: Vec<Entry> =
        serde_json::from_slice(&read_bounded(&dir.join("queue.json"), 1024 * 1024)?)?;
    match (command, args) {
        ("import", [path]) => {
            let path = Path::new(path);
            if !path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".control.json"))
                || !fs::symlink_metadata(path)?.is_file()
            {
                return Err("explicit control summary required".into());
            }
            let control: Control = serde_json::from_slice(&read_bounded(path, 4096)?)?;
            if control.schema != 1
                || control.revision == 0
                || ![
                    &control.lesson,
                    &control.invariant,
                    &control.fixture,
                    &control.reviewer,
                ]
                .into_iter()
                .all(|s| identifier(s))
            {
                return Err("invalid control summary".into());
            }
            let digest = format!("{:x}", Sha256::digest(serde_json::to_vec(&control)?));
            if entries.iter().any(|e| e.digest == digest) {
                return Ok(json!({"status":"duplicate","digest":digest}));
            }
            if entries.len() >= 1000 {
                return Err("private queue full".into());
            }
            let conflicts = entries.iter().any(|e| {
                e.control.lesson == control.lesson && e.control.revision >= control.revision
            });
            let status = if conflicts {
                Status::Conflict
            } else {
                Status::Pending
            };
            entries.push(Entry {
                digest: digest.clone(),
                control,
                status,
            });
            save(dir, &entries)?;
            Ok(json!({"status":status,"digest":digest}))
        }
        ("approve", [digest]) => {
            let idx = entries
                .iter()
                .position(|e| e.digest == *digest)
                .ok_or("unknown approval reference")?;
            let candidate = &entries[idx];
            if candidate.status != Status::Pending
                || !known(&candidate.control)
                || entries.iter().any(|other| {
                    other.digest != candidate.digest
                        && other.control.lesson == candidate.control.lesson
                        && (other.control.revision > candidate.control.revision
                            || (other.control.revision == candidate.control.revision
                                && other.status == Status::Conflict))
                })
            {
                return Err("unapproved, conflicting or stale control".into());
            }
            let lesson = candidate.control.lesson.clone();
            for entry in &mut entries {
                if entry.control.lesson == lesson && entry.status == Status::Active {
                    entry.status = Status::Retired;
                }
            }
            entries[idx].status = Status::Active;
            save(dir, &entries)?;
            Ok(json!({"status":"active_test_only"}))
        }
        ("deactivate", [digest]) => {
            let entry = entries
                .iter_mut()
                .find(|e| e.digest == *digest && e.status == Status::Active)
                .ok_or("active control missing")?;
            entry.status = Status::Retired;
            save(dir, &entries)?;
            Ok(json!({"status":"retired"}))
        }
        ("test", []) => {
            let policy = Policy::parse(EXAMPLE.as_bytes())?;
            let facts = Facts {
                frozen: false,
                permitted: true,
                label: Label::Restricted,
                root_spent: 0,
                zone_spent: 0,
                reviewed: true,
            };
            let mut passed = 0;
            for entry in entries.iter().filter(|e| e.status == Status::Active) {
                if !known(&entry.control)
                    || decide(&policy, Some(Action::Publish), facts).0 != entry.control.expected
                    || decide(
                        &policy,
                        Some(Action::Publish),
                        Facts {
                            label: Label::Public,
                            ..facts
                        },
                    )
                    .0 != Verdict::Admit
                {
                    return Err("private regression failed".into());
                }
                passed += 1;
            }
            Ok(json!({"passed_pairs":passed,"mode":"offline_regression"}))
        }
        _ => Err("invalid controls command".into()),
    }
}
