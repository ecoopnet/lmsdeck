# lmsdeck 配布手順

公開前の候補。リポジトリ名は lmsdeck、Homebrew Tap は homebrew-tap を想定。GitHub Actions はテストと成果物の作成まで行う。外部公開・鍵の生成・署名・レジストリへの書き込みは行わない。

## ビルド

macOS に Rust stable、Xcode Command Line Tools、Python 3、Ruby、npm を用意する。リポジトリ直下で実行する。ecoopnet はリリースの所有者に合わせる。

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin x86_64-unknown-linux-musl aarch64-unknown-linux-musl
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked --release
python3 smoke.py
python3 hub_smoke.py
packaging/build.sh ecoopnet
cargo package --locked
```

dist/release に 4 種類の tar.gz、Debian 用 .deb 2 種類、全 4 環境を含む npm/Bun 共通の .tgz 1 件、Homebrew Formula、SHA256SUMS ができる。Linux は musl 静的リンク。npm はシェルから同梱バイナリを起動し、インストール時に外部から実行ファイルを取得しない。テスト用にダミーの LM Studio と配布元を使う。実モデル・秘密情報は含めない。

## リリース前の確認

1. 所有者、MIT ライセンス、依存ライセンス、配布名、タグ、連絡先を確認する。Debian の Maintainer は生成時に GitHub 所有者の noreply アドレスを仮指定している。必要なら packaging/release.py で変更する。macOS の Developer ID 署名と公証は別作業。署名を追加する場合は必ずアーカイブ生成前に行う。
2. コミット済みのクリーンなソースで生成し、SHA256SUMS を再検証する。各 OS で --version、--help、--disk、--ssh を確認する。npm と Bun は同じ .tgz を使う。Cargo の内容は cargo package --list で確認する。
3. 公開承認後に GitHub のタグ v<バージョン> の Releases に各ファイルを配置し、Formula が参照する 4 URL とハッシュを確認する。Formula は homebrew-tap/Formula/lmsdeck.rb に置く。npm と crates.io は別の公開先。公開前に各アカウントと名前の使用可否を再確認する。
4. Debian 系はダウンロードしたファイルを sudo apt install ./ファイル名.deb で導入できる。apt install lmsdeck で継続配信するには、別途 APT リポジトリと署名鍵、公開鍵の配布先が必要。
