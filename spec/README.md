# S3A Blood Spec Layer (`spec/`)

This directory is the formal executable specification layer for `s3a-storage`'s five P0 invariants (`S3A-1` through `S3A-5`). It is intentionally **spec-only** and has zero Cargo/Rust dependencies.

## Contents

- `CHARTER.md` — Human-dialect charter defining `S3A-1`..`S3A-5`, owners, models, and required mutants.
- `s3a_p0.blood` — Executable Blood `verify.Model` specifications (sound + mutant) for all 5 P0 invariants.
- `s3a_p0_tests.blood` — Blood `test` suite verifying all 5 sound models (`Proved`) and `verify.assert_all_break` across all 5 mutants (`Caught`).
- `package.blood` / `package.lock` — Blood package manifest pinning `verify` (`0.0.26`).
- `charter-manifest.json` — SHA-256 manifest of `CHARTER.md` and `s3a_p0.blood` plus clause-to-model mapping.
- `check-charter-sync.py` — Rust-free sync gate verifying `CHARTER.md` and `s3a_p0.blood` match `charter-manifest.json`.
- `fixtures/` — Language-neutral JSON mutant witness fixtures (`p0_1_*` .. `p0_5_*`) for future Rust conformance tests.

## Toolchain Pin & Windows Prerequisites

- **Blood version:** `v0.0.26` (`blood 0.0.26 (#bc72da73, store vintage #71806d94)`)
- **Blood repository commit:** `39cd6a45d` (`https://github.com/anomalyco/blood`)
- **Windows prerequisites:**
  - `LLVM.LLVM` (23.1.7+, providing `clang.exe` and `lld-link.exe`; note `LLVM-MinGW` alone lacks `lld-link.exe`)
  - `Microsoft.VisualStudio.2022.BuildTools` with `Microsoft.VisualStudio.Workload.VCTools` (providing `msvcrt.lib` and Windows SDK libs)
  - Environment:
    ```powershell
    $env:PATH = "C:\Program Files\LLVM\bin;" + $env:PATH
    $env:BLOOD_CC = "C:\Program Files\LLVM\bin\clang.exe"
    $env:BLOOD_STD_STORE = "<path-to-blood>\std-store"
    ```

## Running the Gate

From `spec/`:

```powershell
blood check
blood test
blood run
```

And to verify charter/spec hash sync (from repo root):

```powershell
python spec/check-charter-sync.py
```

## CI Policy

**Rust CI never requires the Blood toolchain.** `blood` is a dev-only verification tool, not a crate dependency. If the Blood toolchain is unavailable in an environment, the spec gate status is **`skipped-unverified`**, never green-by-absence.
