# AegisSec Gate 0.1.0 | Local qualification on Garuda Linux

**23 December 2026 · Research prototype · Synthetic workload**

**Full qualification failed on admission latency.** The maintainer ran the
suite again from a clean source copy. It passed 33 of 34 checks, including
Chromium interaction and layout. Only `durable_target` failed. The runner
returned exit code 1. The 20 ms threshold stayed in force.

## Run history

| Exercise | Result | Observations |
| --- | --- | --- |
| Initial full run | FAIL, 32 of 34 passed | Chromium keyboard activation and durable admission latency failed. |
| Focused Chromium recheck | PASS at both widths | The revised driver tested the saved report. Its result applies to this check alone. |
| Full rerun from clean source | FAIL, 33 of 34 passed | The browser passed on a fresh report. All three admission rounds exceeded the target. |

## Functional results of the full rerun

The eight Python harness tests passed before the qualification began.
They are separate from the 34 checks. The Rust suite is one of those checks.

| Check | Observed result |
| --- | --- |
| Rust release suite | 24 tests passed. Formatting and Clippy passed. |
| Local Linux operator | Clean and interrupted recovery checks passed. The scoped freeze survived process restart in the tested setup. |
| MCP | The SDK corpus and CLI demonstration checks passed using Python MCP 1.23.3. |
| Synthetic drill | Six cases passed. The independent reader counted 39 steps, 24 policy decisions, 14 control results, one linked duplicate and 13 local arrivals. |
| Browser rendering | Firefox screenshot checks passed at 1280 and 375 pixels. |
| Chromium keyboard and layout | Passed at 1280 and 375 pixels. Tab reached the first summary. Enter opened it. Content and identifiers were visible without horizontal overflow. |

In the initial run, Enter did not expand the case. The revised driver sends
a character-producing Enter key event and starts each viewport in a separate
document. The focused recheck used Chrome for Testing 159.0.8154.6.

## Durable admission under the actual gate

The acceptance rule requires **P95 below 20 ms in every one of three valid
non-diagnostic rounds**. Both runs used a release binary and a single client.
Admission covers invocation through entry to the local receiver, including
the committed reservation. Receiver persistence and the receipt commit follow.

| P95 in milliseconds | Round 1 | Round 2 | Round 3 | Median of round P95s |
| --- | ---: | ---: | ---: | ---: |
| Initial full run | 74.985 | 46.973 | 62.026 | 62.026 |
| Full rerun from clean source | 45.235 | 46.894 | 49.578 | 46.894 |

The benchmark used 20 warm-ups followed by 100 measured operations per
round and the nearest-rank percentile. The median column summarizes three
round-level values. Each round of the clean rerun reconciled 120 receiver
records and 240 control records, including warm-ups. The two runs used the
same gate implementation. The lower values in the rerun do not establish a
performance improvement.

The diagnostic measurement from the initial full run attributed a median
96.48% of admission time to synchronizing the snapshot file and its parent
directory. The P95 of their per-operation sum was 44.847 ms. These diagnostic
figures describe the initial run only.

## Isolated storage experiment

Each profile wrote 4 KiB per operation on the local project volume. Each
round used 20 warm-ups and 100 measured writes. Profile order rotated, with
the same payloads across profiles within a round. The probe checked final
file contents after closing the files, outside the timed interval.

| P95 in milliseconds | Round 1 | Round 2 | Round 3 | Median of round P95s |
| --- | ---: | ---: | ---: | ---: |
| Snapshot, file sync, rename and directory sync | 48.941 | 47.061 | 81.908 | 48.941 |
| Append to an existing file and fdatasync | 21.893 | 22.248 | 22.467 | 22.248 |
| Write initialized slots and fdatasync | 21.951 | 23.194 | 23.285 | 23.194 |

The append probe had the lowest P95 in each round. Its median round P95
was 54.54% lower than the snapshot probe's. The probes cover different
persistence operations and exclude policy evaluation, recovery and actual
receiver dispatch. They establish no end-to-end speedup or equivalent crash
guarantee. Even the best append round exceeded 20 ms on this host.

**Recommendation for the prototype.** Retain the snapshot path and
the existing threshold. If a write-ahead log is evaluated, first test the
write path on the intended storage. Require recovery of freeze state,
spending, classifications and consumed approvals, plus preservation of the
no-retry rule for uncertain deliveries. Repeat the same admission benchmark
with the actual implementation before claiming a performance improvement.

## Scope and reproduction

The host used x86-64 Garuda Linux, Btrfs on an encrypted local volume,
and the system Rust 1.100.1 release toolchain. The qualification scripts
support a separate pinned toolchain. Both full runs used the system toolchain.

The recorded SHA-256 digest of the build input manifest is
`75b3d464e08279e938c3963e8dcfab657c9e3df4e9b82cf91e111eebad70abf0`.
Compare it with `build.build_inputs_sha256` in a fresh summary. The 17 listed
inputs cover the Cargo files, Rust sources, fixture JSON files and the SDK
host example. This digest excludes the Python and browser drivers, tests,
documentation and compiler. It cannot authenticate a build or a measurement.

The clean rerun used the same 45 non-Markdown project files as this preview.
The results were written into the documentation afterwards. To compare those
45 files, run the following command from the project root on Linux.

```sh
python3 -B scripts/project_manifest.py | grep -v '\.md$' | sha256sum
```

The expected digest is
`b2a3017c3fbb595120410c96221c0fb57bc2754b19cb044340f14a951354e645`.
This comparison covers the manifest entries only. It cannot detect arbitrary
extra files in the working tree.

From the project root with the locked dependencies and test tools available,
run the following commands. The qualification script prints the new output
directory and retains its summary even when a required check fails.

```sh
python3 scripts/test_qualification.py -v
python3 scripts/qualify_local.py --system-toolchain
```

For a separate recheck, replace the example directory with the one printed
by the full run. The recheck stores its own records in a new directory.

```sh
python3 scripts/recheck_local.py .local/NAME_OF_PREVIOUS_RUN
```

This note summarizes maintainer-supplied local outputs. Evidence is unsigned.
The receiver ledger establishes local arrivals for registered synthetic
actions. Real business effects, isolation against independent OS principals,
power-loss recovery, unregistered routes and production readiness remain
unverified.
