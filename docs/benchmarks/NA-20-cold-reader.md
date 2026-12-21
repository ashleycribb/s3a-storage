# NA-20 Cold-Reader Point-Lookup Benchmark Report

- **Schema:** `s3a.cold-reader-benchmark/v1` (v1)
- **Generated (UTC):** 2026-12-21T19:13:28Z
- **Machine:** linux / x86_64 / INTEL(R) XEON(R) PLATINUM 8581C CPU @ 2.10GHz (4 cores)
- **Filesystem / Storage:** `overlay` (virtualized devbox volume (underlying NVMe/SSD model unknown))
- **Build Profile / Toolchain:** `release` / `rustc 1.100.0 (0ef1bc386 2026-11-09)`
- **Cache State:** cold process, warm-or-unknown OS cache (`drop_caches` available: `false`) — /proc/sys/vm/drop_caches is not writable by non-root; each cold trial spawns a fresh OS process
- **SQLite Baseline:** measured via native sqlite3 CLI `/opt/android-sdk/platform-tools/sqlite3` (3.50.6 2025-09-22 18:50:24 9cc554372371e07bf01d8070a64d461ac85b91be6eef0e642ed129a0c7fa8105 (64-bit)); zero new Cargo dependencies

## Method & Limits

- **`range_sim` is a simulation**: it wraps byte-range reads and counts requests and bytes served, NOT object-storage network latency.
- **Cold process ≠ cold OS page cache**: each cold trial spawns a fresh OS process, but when `drop_caches` is not permitted, the OS page cache state is warm-or-unknown.
- **One machine ≠ every machine**: numbers below apply only to the stated hardware, filesystem, and build profile.
- **Target bar (`sub-millisecond`)**: sub-millisecond is the external article's bar, not a claim S3A makes unless a receipt on stated hardware earns it.

## Results

| Config | Layout | Access | By | Pos | Verify | Cache | Records | Trials (fail) | Wall p50/p90/p99 (us) | Internal p50/p90/p99 (us) | Bytes Read / Archive | Reqs | Slabs Touched / Total (Skip) |
|---|---|---|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| `s3a_packed_sealed_v2_key_mid_100` | `packed_sealed_v2` | `range_sim` | `key` | `middle` | `true` | `cold_process_unknown_os_cache` | 100 | 25 (0) | 1552/1663/1792 | 105/123/137 | 9784 / 46640 | 6 | 1 / 10 (9) |
| `s3a_packed_sealed_v2_doi_mid_100` | `packed_sealed_v2` | `range_sim` | `doi` | `middle` | `true` | `cold_process_unknown_os_cache` | 100 | 25 (0) | 1555/1741/1892 | 109/151/151 | 14904 / 46640 | 16 | 1 / 10 (9) |
| `baseline_full_unpack_key_mid_100` | `packed_sealed_v2` | `full_unpack` | `key` | `middle` | `true` | `cold_process_unknown_os_cache` | 100 | 25 (0) | 1496/1588/1673 | 97/109/116 | 46640 / 46640 | 1 | 11 / 11 (0) |
| `baseline_jsonl_scan_key_mid_100` | `jsonl` | `jsonl_scan` | `key` | `middle` | `false` | `cold_process_unknown_os_cache` | 100 | 25 (0) | 1451/1554/2360 | 28/35/42 | 10709 / 20999 | 1 | 1 / 1 (0) |
| `baseline_sqlite_key_mid_100` | `sqlite_indexed` | `local_file` | `key` | `middle` | `false` | `cold_process_unknown_os_cache` | 100 | 25 (0) | 2484/2720/3008 | 2484/2720/3008 | 0 / 28672 | 0 | 0 / 0 (0) |
| `s3a_packed_sealed_v2_key_mid_10000` | `packed_sealed_v2` | `range_sim` | `key` | `middle` | `true` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 1518/1753/2017 | 117/147/179 | 25176 / 1241680 | 6 | 1 / 100 (99) |
| `s3a_packed_sealed_v2_doi_mid_10000` | `packed_sealed_v2` | `range_sim` | `doi` | `middle` | `true` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 1537/1700/1779 | 193/227/259 | 125528 / 1241680 | 110 | 5 / 100 (93) |
| `baseline_full_unpack_key_mid_10000` | `packed_sealed_v2` | `full_unpack` | `key` | `middle` | `true` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 2072/2300/2483 | 636/809/870 | 1241680 / 1241680 | 1 | 101 / 101 (0) |
| `baseline_jsonl_scan_key_mid_10000` | `jsonl` | `jsonl_scan` | `key` | `middle` | `false` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 2495/2678/2909 | 1080/1189/1280 | 1050609 / 2102999 | 1 | 1 / 1 (0) |
| `baseline_sqlite_key_mid_10000` | `sqlite_indexed` | `local_file` | `key` | `middle` | `false` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 2170/2507/2704 | 2170/2507/2704 | 0 / 1540096 | 0 | 0 / 0 (0) |
| `s3a_packed_sealed_v2_key_first_10000` | `packed_sealed_v2` | `range_sim` | `key` | `first` | `true` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 1490/1634/1732 | 117/167/182 | 25176 / 1241680 | 6 | 1 / 100 (99) |
| `s3a_packed_sealed_v2_key_last_10000` | `packed_sealed_v2` | `range_sim` | `key` | `last` | `true` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 1424/1527/1578 | 114/121/124 | 25176 / 1241680 | 6 | 1 / 100 (99) |
| `s3a_packed_sealed_v2_key_miss_10000` | `packed_sealed_v2` | `range_sim` | `key` | `miss` | `true` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 1396/1535/1570 | 103/118/130 | 8792 / 1241680 | 4 | 0 / 100 (100) |
| `s3a_packed_sealed_v2_key_withheld_10000` | `packed_sealed_v2` | `range_sim` | `key` | `withheld` | `true` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 1426/1495/1608 | 112/124/149 | 25176 / 1241680 | 6 | 1 / 100 (99) |
| `s3a_packed_sealed_v2_local_key_mid_10000` | `packed_sealed_v2` | `local_file` | `key` | `middle` | `true` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 1430/1617/1646 | 113/122/127 | 25176 / 1241680 | 6 | 1 / 100 (99) |
| `s3a_packed_sealed_v2_noverify_key_mid_10000` | `packed_sealed_v2` | `range_sim` | `key` | `middle` | `false` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 1530/1658/3994 | 115/138/210 | 25176 / 1241680 | 6 | 1 / 100 (99) |
| `s3a_warm_packed_sealed_v2_key_mid_10000` | `packed_sealed_v2` | `local_file` | `key` | `middle` | `true` | `warm_in_process` | 10000 | 25 (0) | 17/17/19 | 17/17/19 | 25176 / 1241680 | 6 | 1 / 100 (99) |
| `s3a_stride_unsealed_key_mid_10000` | `stride_unsealed` | `range_sim` | `key` | `middle` | `true` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 1841/2114/2278 | 258/311/341 | 314376 / 13238784 | 105 | 1 / 100 (99) |
| `s3a_stride_sealed_v2_key_mid_10000` | `stride_sealed_v2` | `range_sim` | `key` | `middle` | `true` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 1753/1919/2402 | 237/287/328 | 270936 / 13247056 | 6 | 1 / 100 (99) |
| `s3a_packed_unsealed_key_mid_10000` | `packed_unsealed` | `range_sim` | `key` | `middle` | `true` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 1690/2077/4050 | 145/216/304 | 68616 / 1233408 | 105 | 1 / 100 (99) |
| `s3a_manifest_slots_unsealed_key_mid_10000` | `manifest_slots_unsealed` | `range_sim` | `key` | `middle` | `true` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 1744/1915/2138 | 243/293/339 | 314376 / 13238784 | 105 | 1 / 100 (99) |
| `s3a_manifest_slots_packed_sealed_v2_key_mid_10000` | `manifest_slots_packed_sealed_v2` | `range_sim` | `key` | `middle` | `true` | `cold_process_unknown_os_cache` | 10000 | 25 (0) | 1608/1760/2109 | 125/138/153 | 25176 / 1241680 | 6 | 1 / 100 (99) |
| `s3a_packed_sealed_v2_key_mid_100000` | `packed_sealed_v2` | `range_sim` | `key` | `middle` | `true` | `cold_process_unknown_os_cache` | 100000 | 25 (0) | 1626/1779/2051 | 173/199/230 | 70040 / 9851280 | 6 | 1 / 200 (199) |
| `s3a_packed_sealed_v2_doi_mid_100000` | `packed_sealed_v2` | `range_sim` | `doi` | `middle` | `true` | `cold_process_unknown_os_cache` | 100000 | 25 (0) | 3759/3901/4023 | 2244/2423/2522 | 2580888 / 9851280 | 255 | 50 / 200 (102) |
| `baseline_full_unpack_key_mid_100000` | `packed_sealed_v2` | `full_unpack` | `key` | `middle` | `true` | `cold_process_unknown_os_cache` | 100000 | 25 (0) | 5976/8161/9262 | 4114/6149/7291 | 9851280 / 9851280 | 1 | 201 / 201 (0) |
| `baseline_jsonl_scan_key_mid_100000` | `jsonl` | `jsonl_scan` | `key` | `middle` | `false` | `cold_process_unknown_os_cache` | 100000 | 25 (0) | 12661/13943/15434 | 11156/12332/13873 | 10558680 / 21129419 | 1 | 1 / 1 (0) |
| `baseline_sqlite_key_mid_100000` | `sqlite_indexed` | `local_file` | `key` | `middle` | `false` | `cold_process_unknown_os_cache` | 100000 | 25 (0) | 2441/2609/2893 | 2441/2609/2893 | 0 / 15663104 | 0 | 0 / 0 (0) |

## Stage Breakdown (median / p90 / p99 in us)

| Config | Trials | Open | Skip (Zonemap/Bloom) | Extract | Verify |
|---|---:|---:|---:|---:|---:|
| `s3a_packed_sealed_v2_key_mid_100` | 25 | 68/77/103 | 27/29/34 | 5/8/24 | 1/4/6 |
| `s3a_packed_sealed_v2_doi_mid_100` | 25 | 68/76/108 | 34/45/79 | 2/4/5 | 1/3/5 |
| `baseline_full_unpack_key_mid_100` | 25 | 88/98/110 | 0/0/0 | 7/9/9 | 3/3/3 |
| `baseline_jsonl_scan_key_mid_100` | 25 | 0/0/0 | 0/0/0 | 28/35/42 | 0/0/0 |
| `s3a_packed_sealed_v2_key_mid_10000` | 25 | 62/84/121 | 41/47/52 | 2/3/4 | 7/11/12 |
| `s3a_packed_sealed_v2_doi_mid_10000` | 25 | 62/90/101 | 86/114/120 | 3/6/77 | 28/30/31 |
| `baseline_full_unpack_key_mid_10000` | 25 | 537/678/729 | 0/0/0 | 94/130/148 | 14/70/77 |
| `baseline_jsonl_scan_key_mid_10000` | 25 | 0/0/0 | 0/0/0 | 1080/1188/1279 | 0/0/0 |
| `s3a_packed_sealed_v2_key_first_10000` | 25 | 66/85/108 | 39/61/93 | 2/2/3 | 7/11/17 |
| `s3a_packed_sealed_v2_key_last_10000` | 25 | 62/68/70 | 38/41/53 | 2/3/3 | 7/10/11 |
| `s3a_packed_sealed_v2_key_miss_10000` | 25 | 63/71/83 | 39/41/67 | 0/0/0 | 0/0/0 |
| `s3a_packed_sealed_v2_key_withheld_10000` | 25 | 62/67/97 | 37/42/51 | 2/2/3 | 7/10/11 |
| `s3a_packed_sealed_v2_local_key_mid_10000` | 25 | 61/66/78 | 38/45/46 | 2/3/8 | 7/9/11 |
| `s3a_packed_sealed_v2_noverify_key_mid_10000` | 25 | 67/93/96 | 41/44/110 | 2/2/20 | 0/0/0 |
| `s3a_warm_packed_sealed_v2_key_mid_10000` | 25 | 1/1/2 | 9/9/9 | 0/0/0 | 5/5/5 |
| `s3a_stride_unsealed_key_mid_10000` | 25 | 71/80/85 | 56/72/128 | 104/147/155 | 4/7/11 |
| `s3a_stride_sealed_v2_key_mid_10000` | 25 | 72/84/110 | 42/46/61 | 93/118/138 | 10/12/13 |
| `s3a_packed_unsealed_key_mid_10000` | 25 | 73/101/147 | 56/85/210 | 6/10/12 | 4/6/7 |
| `s3a_manifest_slots_unsealed_key_mid_10000` | 25 | 75/82/98 | 55/70/103 | 95/133/134 | 1/3/4 |
| `s3a_manifest_slots_packed_sealed_v2_key_mid_10000` | 25 | 70/81/99 | 40/49/52 | 2/3/4 | 7/10/11 |
| `s3a_packed_sealed_v2_key_mid_100000` | 25 | 68/77/81 | 57/68/108 | 9/14/16 | 32/45/61 |
| `s3a_packed_sealed_v2_doi_mid_100000` | 25 | 68/84/95 | 164/198/211 | 181/248/328 | 1515/1637/1732 |
| `baseline_full_unpack_key_mid_100000` | 25 | 3383/5132/6004 | 0/0/0 | 717/1142/1286 | 557/967/1097 |
| `baseline_jsonl_scan_key_mid_100000` | 25 | 0/0/0 | 0/0/0 | 11156/12332/13873 | 0/0/0 |

## Notes

- range_sim counts logical byte-range requests/bytes, not network latency
- DOI lookup skips slabs via 960-bit blocked-Bloom filter after reading 512B tile headers
- full-archive read baseline (copying world)
- linear JSONL scan baseline (no-format world)
- native sqlite3 CLI subprocess (zero new Cargo deps); internal bytes/pages not exposed by CLI
- range_sim simulation
- consent-withheld record stays withheld; no payload returned
- local file selective read with full verification
- no-verify variant (labeled contrast only; NOT the headline)
- same-process repeated lookup (warm contrast, not cold-process headline)
- layout comparison (range_sim simulation)
