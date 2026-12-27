# THIRD-PARTY.md

> What this file solves: Declares the project's own license, lists every third-party component with its chosen license and copyright, attaches required license full texts, and records asset sources and pending items.

## 1. Project's Own Declaration

| Field | Value |
| --- | --- |
| Project | Pagella |
| Copyright holder | Pagella contributors |
| Year | 2026 |
| License | MIT |
| SPDX identifier | `MIT` |

The project applies the MIT license to the whole repository as a single license; there is no per-directory license split. The full text is in [LICENSE](./LICENSE).

## 2. Third-Party Component List

Component data is taken from `cargo metadata` for `Cargo.lock` at the date of this file (2026-12-18). Where a crate declares a dual or triple license, this project uses it under the **MIT** option; the declared expression is shown for reference. Copyright lines reproduce the `authors` field of each crate's manifest; where the manifest lists none, see the upstream repository's LICENSE/NOTICE file.

### 2.1 Direct dependencies

| Component | Version | License (elected) | Copyright / authors (as declared) | Repository |
| --- | --- | --- | --- | --- |
| `miniz_oxide` | 0.9.1 | MIT (elected; declared `MIT OR Zlib OR Apache-2.0`) | Frommi <daniil.liferenko@gmail.com>; oyvindln <oyvindln@users.noreply.github.com>; Rich Geldreich richgel99@gmail.com | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| `serde_json` | 1.0.157 | MIT (elected; declared `MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/serde-rs/json |
| `sha2` | 0.10.9 | MIT (elected; declared `MIT OR Apache-2.0`) | RustCrypto Developers | https://github.com/RustCrypto/hashes |
| `ttf-parser` | 0.25.1 | MIT (elected; declared `MIT OR Apache-2.0`) | Caleb Maclennan <caleb@alerque.com>; Laurenz Stampfl <laurenz.stampfl@gmail.com>; Yevhenii Reizner <razrfalcon@gmail.com>; خالد حسني (Khaled Hosny) <khaled@aliftype.com> | https://github.com/harfbuzz/ttf-parser |

### 2.2 Transitive dependencies

| Component | Version | License (elected) | Copyright / authors (as declared) | Repository |
| --- | --- | --- | --- | --- |
| `adler2` | 2.0.1 | MIT (elected; declared `0BSD OR MIT OR Apache-2.0`) | Jonas Schievink <jonasschievink@gmail.com>; oyvindln <oyvindln@users.noreply.github.com> | https://github.com/oyvindln/adler2 |
| `block-buffer` | 0.10.4 | MIT (elected; declared `MIT OR Apache-2.0`) | RustCrypto Developers | https://github.com/RustCrypto/utils |
| `cfg-if` | 1.0.5 | MIT (elected; declared `MIT OR Apache-2.0`) | Alex Crichton <alex@alexcrichton.com> | https://github.com/rust-lang/cfg-if |
| `cpufeatures` | 0.2.17 | MIT (elected; declared `MIT OR Apache-2.0`) | RustCrypto Developers | https://github.com/RustCrypto/utils |
| `crypto-common` | 0.1.7 | MIT (elected; declared `MIT OR Apache-2.0`) | RustCrypto Developers | https://github.com/RustCrypto/traits |
| `digest` | 0.10.7 | MIT (elected; declared `MIT OR Apache-2.0`) | RustCrypto Developers | https://github.com/RustCrypto/traits |
| `generic-array` | 0.14.7 | MIT (elected; declared `MIT`) | Bartłomiej Kamiński <fizyk20@gmail.com>; Aaron Trent <novacrazy@gmail.com> | https://github.com/fizyk20/generic-array.git |
| `itoa` | 1.0.19 | MIT (elected; declared `MIT OR Apache-2.0`) | David Tolnay <dtolnay@gmail.com> | https://github.com/dtolnay/itoa |
| `libc` | 0.2.191 | MIT (elected; declared `MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-lang/libc |
| `memchr` | 2.8.4 | MIT (elected; declared `Unlicense OR MIT`) | Andrew Gallant <jamslam@gmail.com>; bluss | https://github.com/BurntSushi/memchr |
| `proc-macro2` | 1.0.107 | MIT (elected; declared `MIT OR Apache-2.0`) | David Tolnay <dtolnay@gmail.com>; Alex Crichton <alex@alexcrichton.com> | https://github.com/dtolnay/proc-macro2 |
| `quote` | 1.0.47 | MIT (elected; declared `MIT OR Apache-2.0`) | David Tolnay <dtolnay@gmail.com> | https://github.com/dtolnay/quote |
| `serde` | 1.0.230 | MIT (elected; declared `MIT OR Apache-2.0`) | Erick Tryzelaar <erick.tryzelaar@gmail.com>; David Tolnay <dtolnay@gmail.com> | https://github.com/serde-rs/serde |
| `serde_core` | 1.0.230 | MIT (elected; declared `MIT OR Apache-2.0`) | Erick Tryzelaar <erick.tryzelaar@gmail.com>; David Tolnay <dtolnay@gmail.com> | https://github.com/serde-rs/serde |
| `serde_derive` | 1.0.230 | MIT (elected; declared `MIT OR Apache-2.0`) | Erick Tryzelaar <erick.tryzelaar@gmail.com>; David Tolnay <dtolnay@gmail.com> | https://github.com/serde-rs/serde |
| `syn` | 3.0.10 | MIT (elected; declared `MIT OR Apache-2.0`) | David Tolnay <dtolnay@gmail.com> | https://github.com/dtolnay/syn |
| `typenum` | 1.20.1 | MIT (elected; declared `MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/paholg/typenum |
| `unicode-ident` | 1.0.27 | MIT (elected; declared `(MIT OR Apache-2.0) AND Unicode-3.0`) | David Tolnay <dtolnay@gmail.com> | https://github.com/dtolnay/unicode-ident |
| `version_check` | 0.9.5 | MIT (elected; declared `MIT/Apache-2.0`) | Sergio Benitez <sb@sergio.bz> | https://github.com/SergioBenitez/version_check |
| `zmij` | 1.0.23 | MIT (elected; declared `MIT`) | David Tolnay <dtolnay@gmail.com> | https://github.com/dtolnay/zmij |

`cargo deny check licenses` in CI enforces the allowlist in [deny.toml](./deny.toml).

### 2.3 Additional transitive dependencies (Cargo.lock sync 2026-12-27)

| Component | Version | License (elected) | Copyright / authors (as declared) | Repository |
| --- | --- | --- | --- | --- |
| `der` | 0.7.9 | see repository (`Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/RustCrypto/formats/tree/master/der |
| `either` | 1.19.0 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rayon-rs/either |
| `aes` | 0.8.4 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/RustCrypto/block-ciphers |
| `arbitrary` | 1.5.0 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-fuzz/arbitrary/ |
| `autocfg` | 1.5.1 | see repository (`Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/cuviper/autocfg |
| `base64ct` | 1.8.3 | see repository (`Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/RustCrypto/formats |
| `block-padding` | 0.3.3 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/RustCrypto/utils |
| `bumpalo` | 3.20.4 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/fitzgen/bumpalo |
| `cbc` | 0.1.2 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/RustCrypto/block-modes |
| `cipher` | 0.4.4 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/RustCrypto/traits |
| `const-oid` | 0.9.6 | see repository (`Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/RustCrypto/formats/tree/master/const-oid |
| `crc32fast` | 1.5.6 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/srijs/rust-crc32fast |
| `crossbeam-deque` | 0.8.8 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/crossbeam-rs/crossbeam |
| `crossbeam-epoch` | 0.9.21 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/crossbeam-rs/crossbeam |
| `crossbeam-utils` | 0.8.23 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/crossbeam-rs/crossbeam |
| `crunchy` | 0.2.4 | see repository (`MIT`) | see repository NOTICE | https://github.com/eira-fransham/crunchy |
| `derive_arbitrary` | 1.5.0 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-fuzz/arbitrary |
| `encoding_rs` | 0.8.35 | see repository (`(Apache-2.0 OR MIT) AND BSD-3-Clause`) | see repository NOTICE | https://github.com/hsivonen/encoding_rs |
| `equivalent` | 1.0.3 | see repository (`Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/indexmap-rs/equivalent |
| `fax` | 0.3.0 | see repository (`MIT`) | see repository NOTICE | https://github.com/pdf-rs/fax |
| `flate2` | 1.1.11 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-lang/flate2-rs |
| `futures-core` | 0.3.34 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-lang/futures-rs |
| `futures-task` | 0.3.34 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-lang/futures-rs |
| `futures-util` | 0.3.34 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-lang/futures-rs |
| `getrandom` | 0.2.17 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-random/getrandom |
| `half` | 2.7.1 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/VoidStarKat/half-rs |
| `hashbrown` | 0.17.2 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-lang/hashbrown |
| `indexmap` | 2.14.2 | see repository (`Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/indexmap-rs/indexmap |
| `inout` | 0.1.4 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/RustCrypto/utils |
| `jpeg-decoder` | 0.3.2 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/image-rs/jpeg-decoder |
| `js-sys` | 0.3.108 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys |
| `justbig2` | 0.3.1 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/kihyun1998/justbig2 |
| `lazy_static` | 1.5.1 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-lang-nursery/lazy-static.rs |
| `libm` | 0.2.16 | see repository (`MIT`) | see repository NOTICE | https://github.com/rust-lang/compiler-builtins |
| `log` | 0.4.35 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-lang/log |
| `md5` | 0.7.0 | see repository (`Apache-2.0/MIT`) | see repository NOTICE | https://github.com/stainless-steel/md5 |
| `num-bigint-dig` | 0.8.6 | see repository (`MIT/Apache-2.0`) | see repository NOTICE | https://github.com/dignifiedquire/num-bigint |
| `num-integer` | 0.1.47 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-num/num-integer |
| `num-iter` | 0.1.45 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-num/num-iter |
| `num-traits` | 0.2.19 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-num/num-traits |
| `pem-rfc7468` | 0.7.0 | see repository (`Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/RustCrypto/formats/tree/master/pem-rfc7468 |
| `pin-project-lite` | 0.2.19 | see repository (`Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/taiki-e/pin-project-lite |
| `pkcs1` | 0.7.5 | see repository (`Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/RustCrypto/formats/tree/master/pkcs1 |
| `pkcs8` | 0.10.2 | see repository (`Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/RustCrypto/formats/tree/master/pkcs8 |
| `ppv-lite86` | 0.2.21 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/cryptocorrosion/cryptocorrosion |
| `pure_jpeg2k` | 3.1.0 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/jpfielding/dicos.rs |
| `rand_chacha` | 0.3.1 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-random/rand |
| `rand_core` | 0.6.4 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-random/rand |
| `rand` | 0.8.8 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rust-random/rand |
| `rayon-core` | 1.13.0 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rayon-rs/rayon |
| `rayon` | 1.12.0 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/rayon-rs/rayon |
| `roxmltree` | 0.20.0 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/RazrFalcon/roxmltree |
| `rsa` | 0.9.10 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/RustCrypto/RSA |
| `rustversion` | 1.0.23 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/dtolnay/rustversion |
| `signature` | 2.2.0 | see repository (`Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/RustCrypto/traits/tree/master/signature |
| `simd-adler32` | 0.3.10 | see repository (`MIT`) | see repository NOTICE | https://github.com/mcountryman/simd-adler32 |
| `slab` | 0.4.12 | see repository (`MIT`) | see repository NOTICE | https://github.com/tokio-rs/slab |
| `smallvec` | 1.16.6 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/smallvec/smallvec |
| `spin` | 0.9.9 | see repository (`MIT`) | see repository NOTICE | https://github.com/mvdnes/spin-rs.git |
| `spki` | 0.7.3 | see repository (`Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/RustCrypto/formats/tree/master/spki |
| `subtle` | 2.6.1 | see repository (`BSD-3-Clause`) | see repository NOTICE | https://github.com/dalek-cryptography/subtle |
| `thiserror-impl` | 2.0.21 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/dtolnay/thiserror |
| `thiserror` | 2.0.21 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/dtolnay/thiserror |
| `tokio` | 1.55.0 | see repository (`MIT`) | see repository NOTICE | https://github.com/tokio-rs/tokio |
| `wasi` | 0.11.1+wasi-snapshot-preview1 | see repository (`Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/bytecodealliance/wasi |
| `wasm-bindgen-macro-support` | 0.2.131 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/wasm-bindgen/wasm-bindgen/tree/main/crates/macro-support |
| `wasm-bindgen-macro` | 0.2.131 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro |
| `wasm-bindgen-shared` | 0.2.131 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/shared |
| `wasm-bindgen` | 0.2.131 | see repository (`MIT OR Apache-2.0`) | see repository NOTICE | https://github.com/wasm-bindgen/wasm-bindgen |
| `zerocopy-derive` | 0.8.66 | see repository (`BSD-2-Clause OR Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/google/zerocopy |
| `zerocopy` | 0.8.66 | see repository (`BSD-2-Clause OR Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/google/zerocopy |
| `zeroize` | 1.9.2 | see repository (`Apache-2.0 OR MIT`) | see repository NOTICE | https://github.com/RustCrypto/utils |
| `zip` | 2.6.1 | see repository (`MIT`) | see repository NOTICE | https://github.com/zip-rs/zip2.git |
| `zopfli` | 0.8.4 | see repository (`Apache-2.0`) | see repository NOTICE | https://github.com/zopfli-rs/zopfli |

## 3. License Full-Text Appendix

### 3.1 MIT License (applies to all components above under the elected MIT option)

```text
MIT License

Copyright (c) 2026 Pagella contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### 3.2 Unicode License Agreement (applies to `unicode-ident` data files; declared `(MIT OR Apache-2.0) AND Unicode-3.0`)

```text
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 1991-2023 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.
```

## 4. Modification Statement

No third-party source files are copied into this repository or modified. Cargo dependencies are consumed unmodified from their published registry packages.

## 5. Asset and Data Source Declaration

No third-party images, fonts, or model weights are bundled in this repository. The corpus registry under `corpus/` records per-document source URLs and licenses; document bytes are not committed and are fetched only under the terms recorded in [`corpus/registry.json`](./corpus/registry.json) and [`corpus/README.md`](./corpus/README.md).

## 6. Disclaimer

This file is provided for attribution and license-compliance purposes only and does not constitute legal advice. The license choice for this project was confirmed by the project owner; tooling and templates do not provide legal advice. Third-party components remain under their own licenses and copyright holders.

## 7. Pending Items

| Item | Status | Reason | Planned action |
| --- | --- | --- | --- |
| `ttf-parser` 0.25.1 (direct, via `pagella-render`) | Pending confirmation | RustSec advisory [RUSTSEC-2026-0192](https://rustsec.org/advisories/RUSTSEC-2026-0192): crate is unmaintained; no security upgrade exists | Replace with `skrifa` or `read-fonts` before `1.0.0`; temporarily recorded as an explicit ignore in `deny.toml` |

All other components listed above are resolved from `Cargo.lock` with a declared license from its published manifest. If a dependency is added or upgraded, regenerate this file and re-run `cargo deny check licenses` in the same change.

## Related Files

- Project license: [LICENSE](./LICENSE)
- License allowlist and gate: [deny.toml](./deny.toml)
- Corpus licensing rules: [corpus/README.md](./corpus/README.md)
- README compliance chapter: [README.md](./README.md#third-partymd-compliance-statement)
