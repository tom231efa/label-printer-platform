# 第三方组件许可证与声明

本项目（服务端 `label-printer-platform`、代理 `lp-agent`、协议包 `lp-agent-proto` 与彩色编辑器前端 `frontend/color-editor`）以 MIT 许可证发布（见 [LICENSE](LICENSE)）。
发布产物中包含下列第三方开源组件，均各自按其许可证发布，版权归各自作者所有。经核对，全部运行时依赖均采用与 MIT 兼容的宽松开源许可证，不含强著佐权（传染性）条款。

> **完整版权声明与许可证全文**：请查看同目录纯文本文件 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)（含全部 236 项运行时组件的版权声明、多选一许可证适用说明以及合并去重后的 141 份许可证与声明全文）。本文件与 `THIRD-PARTY-NOTICES.txt` 均由 `node scripts/generate-third-party-licenses.mjs` 离线生成并保持同步。

## 分发随附方式

- **Docker 镜像**：`Dockerfile` 将仓库根目录的 `LICENSE`、`THIRD-PARTY-LICENSES.md` 与 `THIRD-PARTY-NOTICES.txt` 复制到镜像内 `/usr/share/doc/label-printer-platform/`。
- **网页界面与彩色编辑器前端**：彩色编辑器生产依赖由 Vite 打包进 `frontend/color-editor/dist/` 并编译期嵌入服务端二进制（生产压缩产物不保留第三方注释）；服务端提供免登录只读路由 `GET /licenses` 返回 `LICENSE` 与 `THIRD-PARTY-NOTICES.txt` 纯文本，网页左侧栏底部设有“开源许可”图标入口可直接查看。
- **代理二进制（`lp-agent`）**：编译期嵌入 `LICENSE` 与 `THIRD-PARTY-NOTICES.txt`，可通过 `lp-agent licenses` 子命令直接输出；容器内 `/opt/lp-agent/` 与服务端 `/agent/download/` 同目录提供三平台可执行文件、`LICENSE`、`THIRD-PARTY-NOTICES.txt`、`SHA256SUMS`（覆盖二进制与两份声明文件）及安装脚本。

## 一、Rust 运行时依赖（Cargo 工作区）

下表按 `Cargo.lock` 由 `cargo tree --offline --locked -e normal` 与 `cargo metadata --offline --locked` 生成，覆盖公测发布涉及的全部运行目标：
- 服务端 `label-printer-platform`：`x86_64-unknown-linux-gnu`、`x86_64-pc-windows-gnu`
- 代理 `lp-agent`：`x86_64-unknown-linux-musl`、`aarch64-unknown-linux-musl`、`x86_64-pc-windows-gnu`

共 **224** 项运行时 crate（其中 `libsqlite3-sys` 内置 Public Domain 的 SQLite 源码；`aws-lc-sys`、`encoding_rs`、`matchit`、`unicode-ident` 等组合许可证的所有子项均为宽松许可证）。多选一（`OR`）许可证按 MIT 优先等宽松顺序择一适用；各组件完整版权声明与许可证全文见 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)。

| 组件 | 版本 | 使用范围 | 声明许可证 | 选用许可证 | 源码 |
| --- | --- | --- | --- | --- | --- |
| adler2 | 2.0.1 | 服务端 | 0BSD OR MIT OR Apache-2.0 | MIT | https://github.com/oyvindln/adler2 |
| aho-corasick | 1.1.5 | 服务端 | Unlicense OR MIT | MIT | https://github.com/BurntSushi/aho-corasick |
| anyhow | 1.0.105 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/dtolnay/anyhow |
| async-trait | 0.1.92 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/dtolnay/async-trait |
| atoi_simd | 0.18.1 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/RoDmitry/atoi_simd |
| atomic-waker | 1.1.2 | 服务端 + 代理 | Apache-2.0 OR MIT | MIT | https://github.com/smol-rs/atomic-waker |
| aws-lc-rs | 1.19.0 | 服务端 + 代理 | ISC AND (Apache-2.0 OR ISC) | ISC | https://github.com/aws/aws-lc-rs |
| aws-lc-sys | 0.47.0 | 服务端 + 代理 | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | ISC AND Apache-2.0 AND MIT AND BSD-3-Clause AND MIT-0 | https://github.com/aws/aws-lc-rs |
| axum-core | 0.5.6 | 服务端 | MIT | MIT | https://github.com/tokio-rs/axum |
| axum | 0.8.9 | 服务端 | MIT | MIT | https://github.com/tokio-rs/axum |
| base64 | 0.23.1 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/marshallpierce/rust-base64 |
| bitflags | 2.13.2 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/bitflags/bitflags |
| block-buffer | 0.12.1 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/RustCrypto/utils |
| bumpalo | 3.20.4 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/fitzgen/bumpalo |
| bytemuck | 1.25.2 | 服务端 | Zlib OR Apache-2.0 OR MIT | MIT | https://github.com/Lokathor/bytemuck |
| byteorder-lite | 0.1.0 | 服务端 | Unlicense OR MIT | MIT | https://github.com/image-rs/byteorder-lite |
| byteorder | 1.5.0 | 服务端 | Unlicense OR MIT | MIT | https://github.com/BurntSushi/byteorder |
| bytes | 1.12.2 | 服务端 + 代理 | MIT | MIT | https://github.com/tokio-rs/bytes |
| calamine | 0.38.0 | 服务端 | MIT | MIT | https://github.com/tafia/calamine |
| cfb | 0.16.0 | 服务端 | MIT | MIT | https://github.com/mdsteele/rust-cfb |
| cfg-if | 1.0.5 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/cfg-if |
| chacha20 | 0.10.2 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/RustCrypto/stream-ciphers |
| codepage-437 | 0.1.0 | 服务端 | MIT | MIT | https://github.com/nabijaczleweli/codepage-437 |
| codepage | 0.1.3 | 服务端 | Apache-2.0 OR MIT | MIT | https://github.com/hsivonen/codepage |
| color_quant | 1.1.0 | 服务端 | MIT | MIT | https://github.com/image-rs/color_quant.git |
| const-oid | 0.10.3 | 服务端 + 代理 | Apache-2.0 OR MIT | MIT | https://github.com/RustCrypto/formats |
| constant_time_eq | 0.6.2 | 服务端 | CC0-1.0 OR MIT-0 OR Apache-2.0 | MIT-0 | https://codeberg.org/cesarb/constant_time_eq |
| core_detect | 1.0.0 | 服务端 | MIT/Apache-2.0 | MIT | https://github.com/thomcc/core_detect |
| cpufeatures | 0.3.1 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/RustCrypto/utils |
| crc32fast | 1.5.6 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/srijs/rust-crc32fast |
| crypto-common | 0.2.2 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/RustCrypto/traits |
| csv-core | 0.1.13 | 服务端 | Unlicense/MIT | MIT | https://github.com/BurntSushi/rust-csv |
| csv | 1.4.0 | 服务端 | Unlicense/MIT | MIT | https://github.com/BurntSushi/rust-csv |
| data-encoding | 2.11.1 | 服务端 + 代理 | MIT | MIT | https://github.com/ia0/data-encoding |
| debug_unsafe | 0.1.4 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/RoDmitry/debug_unsafe |
| digest | 0.11.3 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/RustCrypto/traits |
| displaydoc | 0.2.7 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/yaahc/displaydoc |
| encoding_rs | 0.8.44 | 服务端 | (Apache-2.0 OR MIT) AND BSD-3-Clause | MIT AND BSD-3-Clause | https://github.com/hsivonen/encoding_rs |
| endi | 1.1.1 | 代理 | MIT | MIT | https://github.com/zeenix/endi |
| equivalent | 1.0.3 | 服务端 | Apache-2.0 OR MIT | MIT | https://github.com/indexmap-rs/equivalent |
| errno | 0.3.15 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/lambda-fairy/rust-errno |
| fallible-iterator | 0.3.0 | 服务端 | MIT/Apache-2.0 | MIT | https://github.com/sfackler/rust-fallible-iterator |
| fallible-streaming-iterator | 0.1.9 | 服务端 | MIT/Apache-2.0 | MIT | https://github.com/sfackler/fallible-streaming-iterator |
| fast-float2 | 0.2.4 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/Alexhuszagh/fast-float-rust |
| fax | 0.2.7 | 服务端 | MIT | MIT | https://github.com/pdf-rs/fax |
| fdeflate | 0.3.7 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/image-rs/fdeflate |
| flate2 | 1.1.11 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/flate2-rs |
| fnv | 1.0.7 | 服务端 | Apache-2.0 / MIT | MIT | https://github.com/servo/rust-fnv |
| foldhash | 0.2.0 | 服务端 | Zlib | Zlib | https://github.com/orlp/foldhash |
| form_urlencoded | 1.2.3 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/servo/rust-url |
| futures-channel | 0.3.34 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/futures-rs |
| futures-core | 0.3.34 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/futures-rs |
| futures-io | 0.3.34 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/futures-rs |
| futures-sink | 0.3.34 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/futures-rs |
| futures-task | 0.3.34 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/futures-rs |
| futures-util | 0.3.34 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/futures-rs |
| getrandom | 0.4.3 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rust-random/getrandom |
| gif | 0.14.2 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/image-rs/image-gif |
| half | 2.7.1 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/VoidStarKat/half-rs |
| hashbrown | 0.17.2 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/hashbrown |
| hashlink | 0.12.2 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/djc/hashlink |
| hex | 0.4.3 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/KokaKiwi/rust-hex |
| http-body-util | 0.1.5 | 服务端 + 代理 | MIT | MIT | https://github.com/hyperium/http-body |
| http-body | 1.1.0 | 服务端 + 代理 | MIT | MIT | https://github.com/hyperium/http-body |
| http | 1.5.0 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/hyperium/http |
| httparse | 1.10.1 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/seanmonstar/httparse |
| httpdate | 1.0.3 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/pyfisch/httpdate |
| hybrid-array | 0.4.15 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/RustCrypto/hybrid-array |
| hyper-rustls | 0.27.10 | 服务端 + 代理 | Apache-2.0 OR ISC OR MIT | MIT | https://github.com/rustls/hyper-rustls |
| hyper-util | 0.1.21 | 服务端 + 代理 | MIT | MIT | https://github.com/hyperium/hyper-util |
| hyper | 1.13.0 | 服务端 + 代理 | MIT | MIT | https://github.com/hyperium/hyper |
| icu_collections | 2.4.0 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_locale_core | 2.4.0 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_normalizer | 2.4.0 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_normalizer_data | 2.4.0 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_properties | 2.4.0 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_properties_data | 2.4.0 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_provider | 2.4.0 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| idna | 1.1.0 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/servo/rust-url/ |
| idna_adapter | 1.2.2 | 服务端 + 代理 | Apache-2.0 OR MIT | MIT | https://github.com/hsivonen/idna_adapter |
| image-webp | 0.2.4 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/image-rs/image-webp |
| image | 0.25.10 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/image-rs/image |
| indexmap | 2.14.2 | 服务端 | Apache-2.0 OR MIT | MIT | https://github.com/indexmap-rs/indexmap |
| ipnet | 2.12.2 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/krisprice/ipnet |
| itoa | 1.0.19 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/dtolnay/itoa |
| libc | 0.2.191 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/libc |
| libsqlite3-sys | 0.40.0 | 服务端 | MIT | MIT | https://github.com/rusqlite/rusqlite |
| linux-raw-sys | 0.12.1 | 代理 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | MIT | https://github.com/sunfishcode/linux-raw-sys |
| litemap | 0.8.3 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| log | 0.4.35 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/log |
| matchit | 0.8.4 | 服务端 | MIT AND BSD-3-Clause | MIT AND BSD-3-Clause | https://github.com/ibraheemdev/matchit |
| memchr | 2.8.3 | 服务端 + 代理 | Unlicense OR MIT | MIT | https://github.com/BurntSushi/memchr |
| mime | 0.3.18 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/hyperium/mime |
| miniz_oxide | 0.8.9 | 服务端 | MIT OR Zlib OR Apache-2.0 | MIT | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| miniz_oxide | 0.9.1 | 服务端 | MIT OR Zlib OR Apache-2.0 | MIT | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| mio | 1.2.5 | 服务端 + 代理 | MIT | MIT | https://github.com/tokio-rs/mio |
| moxcms | 0.8.1 | 服务端 | BSD-3-Clause OR Apache-2.0 | BSD-3-Clause | https://github.com/awxkee/moxcms.git |
| multiversion_no_op | 1.0.0 | 服务端 | Apache-2.0 OR MIT | MIT | https://github.com/hsivonen/multiversion_no_op |
| num-bigint | 0.4.8 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/rust-num/num-bigint |
| num-complex | 0.4.6 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/rust-num/num-complex |
| num-integer | 0.1.47 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/rust-num/num-integer |
| num-iter | 0.1.46 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/rust-num/num-iter |
| num-rational | 0.4.2 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/rust-num/num-rational |
| num-traits | 0.2.19 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/rust-num/num-traits |
| num | 0.4.3 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/rust-num/num |
| nusb | 0.2.9 | 代理 | Apache-2.0 OR MIT | MIT | https://github.com/kevinmehall/nusb |
| once_cell | 1.21.4 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/matklad/once_cell |
| openssl-probe | 0.2.2 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rustls/openssl-probe |
| ordered-stream | 0.2.0 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/danieldg/ordered-stream |
| pdf-writer | 0.15.0 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/typst/pdf-writer |
| percent-encoding | 2.3.2 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/servo/rust-url/ |
| pin-project-lite | 0.2.18 | 服务端 + 代理 | Apache-2.0 OR MIT | MIT | https://github.com/taiki-e/pin-project-lite |
| png | 0.18.1 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/image-rs/image-png |
| potential_utf | 0.1.6 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| proc-macro2 | 1.0.107 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/dtolnay/proc-macro2 |
| pxfm | 0.1.30 | 服务端 | BSD-3-Clause OR Apache-2.0 | BSD-3-Clause | https://github.com/awxkee/pxfm |
| quick-error | 2.0.1 | 服务端 | MIT/Apache-2.0 | MIT | http://github.com/tailhook/quick-error |
| quick-xml | 0.42.0 | 服务端 | MIT | MIT | https://github.com/tafia/quick-xml |
| quote | 1.0.47 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/dtolnay/quote |
| rand | 0.10.4 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rust-random/rand |
| rand_core | 0.10.1 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rust-random/rand_core |
| regex-automata | 0.4.19 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/regex |
| regex-syntax | 0.8.12 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/regex |
| regex | 1.13.2 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/regex |
| reqwest | 0.13.5 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/seanmonstar/reqwest |
| rusqlite | 0.43.0 | 服务端 | MIT | MIT | https://github.com/rusqlite/rusqlite |
| rust_xlsxwriter | 0.104.0 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/jmcnamara/rust_xlsxwriter |
| rustix | 1.1.6 | 代理 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | MIT | https://github.com/bytecodealliance/rustix |
| rustls-native-certs | 0.8.5 | 服务端 + 代理 | Apache-2.0 OR ISC OR MIT | MIT | https://github.com/rustls/rustls-native-certs |
| rustls-pki-types | 1.16.0 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rustls/pki-types |
| rustls-platform-verifier | 0.7.1 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rustls/rustls-platform-verifier |
| rustls-webpki | 0.103.17 | 服务端 + 代理 | ISC | ISC | https://github.com/rustls/webpki |
| rustls | 0.23.46 | 服务端 + 代理 | Apache-2.0 OR ISC OR MIT | MIT | https://github.com/rustls/rustls |
| rustversion | 1.0.23 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/dtolnay/rustversion |
| rxing-one-d-proc-derive | 0.9.2 | 服务端 | Apache-2.0 | Apache-2.0 | https://github.com/rxing-core/rxing/tree/main/crates/one-d-proc-derive |
| rxing | 0.9.4 | 服务端 | Apache-2.0 | Apache-2.0 | https://github.com/rxing-core/rxing |
| ryu | 1.0.23 | 服务端 | Apache-2.0 OR BSL-1.0 | BSL-1.0 | https://github.com/dtolnay/ryu |
| schannel | 0.1.30 | 代理 | MIT | MIT | https://github.com/steffengy/schannel-rs |
| scopeguard | 1.2.0 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/bluss/scopeguard |
| serde | 1.0.229 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/serde-rs/serde |
| serde_core | 1.0.229 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/serde-rs/serde |
| serde_derive | 1.0.229 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/serde-rs/serde |
| serde_json | 1.0.154 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/serde-rs/json |
| serde_path_to_error | 0.1.20 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/dtolnay/path-to-error |
| serde_repr | 0.1.21 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/dtolnay/serde-repr |
| serde_urlencoded | 0.7.1 | 服务端 | MIT/Apache-2.0 | MIT | https://github.com/nox/serde_urlencoded |
| sha1 | 0.11.0 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/RustCrypto/hashes |
| sha2 | 0.11.2 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/RustCrypto/hashes |
| signal-hook-registry | 1.4.8 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/vorner/signal-hook |
| simd-adler32 | 0.3.10 | 服务端 | MIT | MIT | https://github.com/mcountryman/simd-adler32 |
| simdutf8 | 0.1.5 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/rusticstuff/simdutf8 |
| slab | 0.4.12 | 服务端 + 代理 | MIT | MIT | https://github.com/tokio-rs/slab |
| smallvec | 1.16.6 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/smallvec/smallvec |
| socket2 | 0.6.5 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rust-lang/socket2 |
| stable_deref_trait | 1.2.1 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/storyyeller/stable_deref_trait |
| subtle | 2.6.1 | 服务端 + 代理 | BSD-3-Clause | BSD-3-Clause | https://github.com/dalek-cryptography/subtle |
| syn | 2.0.119 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/dtolnay/syn |
| syn | 3.0.10 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/dtolnay/syn |
| sync_wrapper | 1.0.2 | 服务端 + 代理 | Apache-2.0 | Apache-2.0 | https://github.com/Actyx/sync_wrapper |
| synstructure | 0.14.0 | 服务端 + 代理 | MIT | MIT | https://github.com/mystor/synstructure |
| thiserror-impl | 2.0.21 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/dtolnay/thiserror |
| thiserror | 2.0.21 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/dtolnay/thiserror |
| tiff | 0.11.3 | 服务端 | MIT | MIT | https://github.com/image-rs/image-tiff |
| tinystr | 0.8.5 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| tokio-macros | 2.7.2 | 服务端 + 代理 | MIT | MIT | https://github.com/tokio-rs/tokio |
| tokio-rustls | 0.26.6 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/rustls/tokio-rustls |
| tokio-tungstenite | 0.30.0 | 服务端 + 代理 | MIT | MIT | https://github.com/snapview/tokio-tungstenite |
| tokio | 1.54.1 | 服务端 + 代理 | MIT | MIT | https://github.com/tokio-rs/tokio |
| tower-http | 0.6.11 | 服务端 + 代理 | MIT | MIT | https://github.com/tower-rs/tower-http |
| tower-layer | 0.3.3 | 服务端 + 代理 | MIT | MIT | https://github.com/tower-rs/tower |
| tower-service | 0.3.3 | 服务端 + 代理 | MIT | MIT | https://github.com/tower-rs/tower |
| tower | 0.5.3 | 服务端 + 代理 | MIT | MIT | https://github.com/tower-rs/tower |
| tracing-core | 0.1.36 | 服务端 + 代理 | MIT | MIT | https://github.com/tokio-rs/tracing |
| tracing | 0.1.44 | 服务端 + 代理 | MIT | MIT | https://github.com/tokio-rs/tracing |
| try-lock | 0.2.5 | 服务端 + 代理 | MIT | MIT | https://github.com/seanmonstar/try-lock |
| tungstenite | 0.30.0 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/snapview/tungstenite-rs |
| typed-path | 0.13.0 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/chipsenkbeil/typed-path |
| typenum | 1.20.1 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/paholg/typenum |
| unicode-ident | 1.0.27 | 服务端 + 代理 | (MIT OR Apache-2.0) AND Unicode-3.0 | MIT AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident |
| unicode-segmentation | 1.13.3 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/unicode-rs/unicode-segmentation |
| untrusted | 0.9.0 | 服务端 + 代理 | ISC | ISC | https://github.com/briansmith/untrusted |
| url | 2.5.9 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/servo/rust-url |
| utf8_iter | 1.1.0 | 服务端 + 代理 | Apache-2.0 OR MIT | MIT | https://github.com/hsivonen/utf8_iter |
| utf_types | 1.0.0 | 服务端 + 代理 | Apache-2.0 OR MIT | MIT | https://github.com/hsivonen/utf_types |
| uuid | 1.29.3 | 服务端 + 代理 | Apache-2.0 OR MIT | MIT | https://github.com/uuid-rs/uuid |
| want | 0.3.2 | 服务端 + 代理 | MIT | MIT | https://github.com/seanmonstar/want |
| web-time | 1.1.0 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/daxpedda/web-time |
| weezl | 0.1.12 | 服务端 | MIT OR Apache-2.0 | MIT | https://github.com/image-rs/weezl |
| windows-collections | 0.3.2 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/microsoft/windows-rs |
| windows-core | 0.62.2 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/microsoft/windows-rs |
| windows-future | 0.3.2 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/microsoft/windows-rs |
| windows-implement | 0.60.2 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/microsoft/windows-rs |
| windows-interface | 0.59.3 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/microsoft/windows-rs |
| windows-link | 0.2.1 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/microsoft/windows-rs |
| windows-numerics | 0.3.1 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/microsoft/windows-rs |
| windows-result | 0.4.1 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/microsoft/windows-rs |
| windows-strings | 0.5.1 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/microsoft/windows-rs |
| windows-sys | 0.61.2 | 服务端 + 代理 | MIT OR Apache-2.0 | MIT | https://github.com/microsoft/windows-rs |
| windows-threading | 0.2.1 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/microsoft/windows-rs |
| windows | 0.62.2 | 代理 | MIT OR Apache-2.0 | MIT | https://github.com/microsoft/windows-rs |
| winnow | 1.0.5 | 代理 | MIT | MIT | https://github.com/winnow-rs/winnow |
| writeable | 0.6.4 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| yoke-derive | 0.8.4 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| yoke | 0.8.4 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zbus | 6.5.0 | 代理 | MIT | MIT | https://github.com/z-galaxy/zbus/ |
| zbus_macros | 6.5.0 | 代理 | MIT | MIT | https://github.com/z-galaxy/zbus/ |
| zbus_utils | 6.1.0 | 代理 | MIT | MIT | https://github.com/z-galaxy/zbus/ |
| zcheapstr | 1.4.0 | 代理 | MIT | MIT | https://github.com/z-galaxy/zcheapstr/ |
| zerocopy-derive | 0.8.66 | 服务端 | BSD-2-Clause OR Apache-2.0 OR MIT | MIT | https://github.com/google/zerocopy |
| zerocopy | 0.8.66 | 服务端 | BSD-2-Clause OR Apache-2.0 OR MIT | MIT | https://github.com/google/zerocopy |
| zerofrom-derive | 0.1.8 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zerofrom | 0.1.8 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zeroize | 1.9.2 | 服务端 + 代理 | Apache-2.0 OR MIT | MIT | https://github.com/RustCrypto/utils |
| zeroize_derive | 1.5.0 | 服务端 | Apache-2.0 OR MIT | MIT | https://github.com/RustCrypto/utils |
| zerotrie | 0.2.5 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zerovec-derive | 0.11.7 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zerovec | 0.11.9 | 服务端 + 代理 | Unicode-3.0 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zip | 9.9.0 | 服务端 | MIT | MIT | https://github.com/zip-rs/zip2 |
| zlib-rs | 0.6.9 | 服务端 | Zlib | Zlib | https://github.com/trifectatechfoundation/zlib-rs |
| zmij | 1.0.23 | 服务端 + 代理 | MIT | MIT | https://github.com/dtolnay/zmij |
| zopfli | 0.8.4 | 服务端 | Apache-2.0 | Apache-2.0 | https://github.com/zopfli-rs/zopfli |
| zruntime | 0.2.4 | 代理 | MIT | MIT | https://github.com/z-galaxy/zruntime |
| zune-core | 0.5.3 | 服务端 | MIT OR Apache-2.0 OR Zlib | MIT | https://github.com/etemesi254/zune-image |
| zune-jpeg | 0.5.15 | 服务端 | MIT OR Apache-2.0 OR Zlib | MIT | https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg |

> 说明：`Cargo.lock` 中另含构建期/其他平台条件依赖（例如 `cc`、`cmake` 等构建脚本依赖，以及面向 UEFI/macOS 等未发布目标的条件依赖），均不进入上述发布的 Linux/Windows 运行时二进制。

## 二、彩色编辑器前端运行时依赖（`frontend/color-editor`）

下表按 `frontend/color-editor/package.json` 与 `frontend/color-editor/node_modules` 解析实际打包进 `dist/` 并嵌入服务端二进制的生产依赖，共 **12** 项（完整版权声明与许可证全文见 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)）：

| 组件 | 版本 | 声明许可证 | 选用许可证 | 源码 / 主页 |
| --- | --- | --- | --- | --- |
| colord | 2.14.1 | MIT | MIT | https://github.com/omgovich/colord |
| immer | 11.2.13 | MIT | MIT | https://github.com/immerjs/immer#readme |
| its-fine | 2.1.1 | MIT | MIT | https://github.com/pmndrs/its-fine |
| konva | 10.11.0 | MIT | MIT | https://konvajs.org/ |
| normalize-wheel | 1.0.1 | BSD-3-Clause | BSD-3-Clause | https://www.npmjs.com/package/normalize-wheel |
| react-dom | 19.3.1 | MIT | MIT | https://react.dev/ |
| react-easy-crop | 6.2.5 | MIT | MIT | https://ValentinH.github.io/react-easy-crop/ |
| react-konva | 19.3.2 | MIT | MIT | https://konvajs.org/docs/react/index.html |
| react-reconciler | 0.34.0 | MIT | MIT | https://react.dev/ |
| react | 19.3.1 | MIT | MIT | https://react.dev/ |
| scheduler | 0.28.0 | MIT | MIT | https://react.dev/ |
| zustand | 5.1.0 | MIT | MIT | https://github.com/pmndrs/zustand |

> 说明：`@types/*`、`csstype` 等纯 TypeScript 类型声明包以及 `frontend/color-editor/package.json` 的 `devDependencies`（TypeScript、Vite、Vitest、Biome、Playwright 等）仅用于开发、类型检查、测试与前端打包，**不会**打包进前端静态产物，也不会进入最终运行镜像。

## 三、非代码资源（字体、图标、符号与模板）

- **字体**：本项目不捆绑也不分发任何第三方字体文件（不含 `.ttf`/`.otf`/`.woff`/`.woff2`，不请求外部字体 CDN），界面与标签编辑器均使用用户系统已安装的本地字体。
- **图标、插图、符号、边框、贴纸与模板**：仓库内全部视觉素材均为本项目原创绘制或由代码几何生成，按 MIT 许可证随项目发布，不包含任何厂商素材或第三方图标包：
  - 站点图标：`web/favicon.svg`
  - 界面与编辑器图标：`web/icons.js`、`frontend/color-editor/src/ui/icons/icon-paths.ts`
  - 耗材、切割与版式插画：`web/supply-art.js`、`web/cut-mode-art.js`、`web/label-style-art*.js`
  - 单色符号库、边框与模板：`web/symbols-*.json`（10 类共 160 枚）、`web/editor-frames.js`（20 款）、`web/templates-*.json`（8 类共 35 套）
  - 彩色编辑器素材与模板：`frontend/color-editor/src/assets/`（40 枚贴纸、12 款纹理、12 款边框、12 套模板）

## 四、容器基础镜像与静态链接运行时

- **服务端运行镜像**：基于 Debian 官方 `debian:bookworm-slim` 并安装 `ca-certificates` 与 `curl`，其内含系统软件包遵循 Debian 各自开源许可证。
- **静态代理链接运行时**：Linux `x86_64` / `aarch64` 代理在构建阶段静态链接 Debian `musl`（MIT）；Windows `x86_64` 代理使用 Debian `gcc-mingw-w64-x86-64-win32`（MinGW-w64 运行时，含 GCC Runtime Library Exception 3.1），仅动态导入 Windows 系统自带 DLL。
- **可选 HTTPS 网关**：`compose.public.yaml` 使用的官方 `caddy:2-alpine` 镜像基于 Apache-2.0 许可证发布。
