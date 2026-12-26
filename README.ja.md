# lmsdeck

macOS・Linux・Windows の端末から LM Studio を操作できます。モデルのあるマシン、SSH、HTTP API の3通りで利用できます。APIに接続するだけなら手元に LM Studio や `lms` は不要です。

[English](README.md) · [配布ファイル](https://github.com/ecoopnet/lmsdeck/releases/tag/v0.2.0)

## インストール

macOS と Linux では Homebrew を利用できます。

```sh
brew install ecoopnet/tap/lmsdeck
lmsdeck --doctor
lmsdeck --lang ja
```

各OSの ARM64・x86_64 に対応する配布ファイルもあります。ダウンロード後は `SHA256SUMS` と照合してください。macOS・Linux では tar.gz を展開して実行ファイルを PATH に置きます。Windows では ZIP を展開し、PowerShell で `.\lmsdeck.exe --doctor` を実行します。macOS 版は未公証、Windows 版は未署名です。

```sh
# macOS・Linux で npm または Bun を使う場合
npm install -g https://github.com/ecoopnet/lmsdeck/releases/download/v0.2.0/lmsdeck-0.2.0.tgz
bun add -g https://github.com/ecoopnet/lmsdeck/releases/download/v0.2.0/lmsdeck-0.2.0.tgz

# Debian・Ubuntu でダウンロード済みのファイルを使う場合
sudo apt install "./lmsdeck_0.2.0-1_$(dpkg --print-architecture).deb"

# Rust stable と C コンパイラでソースから導入する場合
cargo install --locked --path .
```

## 接続確認

使う予定の端末で `lmsdeck --lang ja --doctor` を実行すると、モデルをロードせずにOS、CPU、接続方式、モデル数を確認できます。モデル未導入なら0件でも正常です。ローカル操作は「接続中」、APIでの管理は「API v1」が目印です。キャッシュ表示の場合は接続を確認できていません。

| 症状 | 確認すること |
|---|---|
| `lms` が見つからない | モデルのあるマシンで `lms --version` を確認し、`LMSDECK_LMS` に実行ファイルの絶対パスを指定するか、APIのURLを指定します。 |
| サーバーに接続できない | サーバーの起動、ホスト名、ポート、TLS証明書を確認します。別マシンから使う場合は、接続可能なURLか下記のSSHトンネルを使います。 |
| アクセス拒否 | トークンと権限を確認します。一覧の参照とロードの権限は異なる場合があります。 |
| 状態不明、操作キーが少ない | 表示されたAPIの種類を確認します。管理にはネイティブAPIかモデルのあるマシンのCLIを使います。 |

WindowsからAPIだけを使う場合は、ZIPの展開先でPowerShellを開き、URLを実際の接続先に置き換えます。

```powershell
$env:LMSDECK_API = 'https://studio.example.org'
.\lmsdeck.exe --lang ja --doctor
.\lmsdeck.exe --lang ja
```

## 接続方法

| 機能 | ホストのCLI・SSH | REST v1 | REST v0 | OpenAI互換 |
|---|---|---|---|---|
| 一覧と検索 | 対応 | 対応 | 対応 | 対応 |
| ロード状態 | 対応 | 対応 | 取得できる範囲 | 不明 |
| 長さと並列数 | 変更可能 | ロード時に長さを指定、並列数は表示のみ | 取得できる長さのみ | 不明 |
| ロードとダウンロード | 対応 | 権限があれば対応 | 不可 | 不可 |
| アンロード | 通常と強制 | 強制のみ | 不可 | 不可 |
| 待ち件数・接続元・見積もり・ディスク・ファイル操作 | ホストの対応範囲 | 不可 | 不可 | 不可 |

### ローカル

LM Studio または llmster と [lms CLI](https://lmstudio.ai/docs/cli) を導入したマシンで `lmsdeck --local --doctor` を実行します。環境変数 `LMSDECK_LMS` に指定した絶対パス、`~/.lmstudio/bin/lms`（Windows は `lms.exe`）、PATH 内の絶対パスの順に探索します。モデル保存先が標準外の場合は、容量表示用に `LMSDECK_MODELS_DIR` で絶対パスを指定できます。

一覧には `lms ls --llm --json`、稼働情報には `lms ps --json` を使用します。古いCLIでは `lms ls --json` も試します。ローカルは言語モデルを対象とし、APIでは埋め込みモデルなどが含まれることもあります。稼働状態を確認できない場合は読み取り専用になります。

### API

[LM Studio のサーバー](https://lmstudio.ai/docs/developer/rest/quickstart)を起動し、実際のURLとポートを確認します。

```sh
lmsdeck --lang ja --api
lmsdeck --api http://127.0.0.1:1234 --doctor
lmsdeck --api https://studio.example.org/team/api/v1 --who
lmsdeck --api http://localhost:1234/v1 --list
```

接続先はコマンド引数、環境変数 `LMSDECK_API` の順で決まります。指定もCLIもない場合は `http://127.0.0.1:1234` を認証情報なしで試します。`--local` はローカル専用です。APIを明示すると、接続失敗時にも手元のモデルやファイルに切り替わりません。

サーバーのルートURLを指定した場合は、エンドポイントがないときに限り REST v1、REST v0、OpenAI互換の順に試します。末尾を `/api/v1`、`/api/v0`、`/v1` にすると方式を固定できます。認証エラーでは探索を中止します。

[認証](https://lmstudio.ai/docs/developer/core/authentication)が必要な場合は `LMSDECK_API_TOKEN` にトークンを設定します。送信先は HTTPS またはループバックに限ります。独自CAの場合は、信頼するCA証明書のPEMファイルを `LMSDECK_CA_CERT` に指定できます。この接続では指定した証明書だけを信頼します。リダイレクトと環境変数のプロキシは使用しません。接続先を変えるときはトークンも合わせて再設定してください。

手元のポートに転送して使う例です。接続先の lmsdeck は不要です。

```sh
ssh -N -L 127.0.0.1:9123:127.0.0.1:1234 studio
# 別の端末で
lmsdeck --lang ja --api http://127.0.0.1:9123
```

REST v1 では未ロードのモデルを選び Enter でロードします。長さを空欄にするとサーバーの既定値が使われます。i でサーバーにダウンロードし、r で進捗を更新できます。画面を閉じてもダウンロードは継続します。処理中かは確認できないため、F と `force` を使う前に他の利用者への影響を確認してください。

## 表示言語

`lmsdeck --lang ja` で日本語になります。起動後は **L** を押して番号または言語コードを入力し、Enter で確定します。画面が小さい場合は End で末尾へ進みます。画面での変更はそのセッションだけに適用されます。

- 英語 `en`、日本語 `ja`、簡体字中国語 `zh-CN`、繁体字中国語 `zh-TW`、韓国語 `ko`
- スペイン語 `es`、ドイツ語 `de`、フランス語 `fr`、ブラジルポルトガル語 `pt-BR`、ロシア語 `ru`

`--lang`、環境変数 `LMSDECK_LANG`、英語の順で決まります。`--lang auto` では LC_ALL、LC_MESSAGES、LANG の順に最初の空でない設定を使い、未対応なら英語になります。毎回日本語にしたい場合はシェル設定に `export LMSDECK_LANG=ja` を追加してください。モデル名、外部コマンドの原文、確認語の `force` と `trash` は変わりません。

## SSH

操作元と接続先の両方に lmsdeck を導入します。操作元には OpenSSH クライアントが必要です。接続先だけに導入する場合は普段どおり ssh でログイン後に lmsdeck を実行します。

```sh
lmsdeck --ssh studio-host
lmsdeck --lang ja --ssh studio-host  # 両側に v0.2.0 以降が必要
lmsdeck --ssh user@host --list
lmsdeck --ssh studio-host --who
lmsdeck --ssh studio-host --disk
lmsdeck --ssh studio-host --version
```

studio-host は接続先の例です。鍵やポート、踏み台は ~/.ssh/config の Host 別名で設定します。通常の SSH のホスト鍵確認を利用します。接続先の PATH と ~/.local/bin、~/.cargo/bin、~/.bun/bin、/opt/homebrew/bin、/usr/local/bin を参照します。接続先には POSIX sh が必要です。

SSH 画面のヘッダには接続先のホスト名が出ます。モデル操作、ダウンロード、ゴミ箱、メモリ・ディスクの確認はすべて接続先で実行されます。LM Studio のポート開放は不要です。POSIX シェルのない Windows ホストには API を利用してください。ジョブ制御には対話シェルでの起動を推奨します。

## ホストのCLI・SSHでの操作

接続方法に応じて利用できるキーを ? で表示します。Ctrl+Z とゴミ箱への移動は Unix 系のみです。接続元の表示には lsof と閲覧権限、Linux のゴミ箱には gio が必要です。

|キー|操作|
|---|---|
|↑ ↓ または k j、/|選択、モデル名の絞り込み。空欄で解除|
|s|選択先に切り替え。複数ロード中なら解放する1件を選択|
|Enter|追加ロード。ロード中なら設定変更|
|p|長さ・並列数を入力して再ロード。長さはEnterで現在値を維持|
|e|メモリ見積もりのみ|
|u|通常アンロード。生成中・待機あり・状態不明の場合は中止|
|w|現在の状態、待ち件数、API 接続元を再取得。CLI では `lmsdeck --who`|
|F|選択したインスタンスを強制アンロード。対象を確認し、`force` と入力して Enter。Esc で中止|
|i|モデル名や Hugging Face URL を入力し、lms get --select で選択|
|d|索引と一致する標準保存先のフォルダを表示。trash と入力した場合のみゴミ箱に移動|
|n|Hugging Face の新着公開 GGUF リポジトリを最大15件取得。番号指定後に lms で版を選択|
|U|選択中のモデルを更新確認。公開 GGUF は同名ファイルと比較。その他は手動検索|
|D|保存先・システム・ホームのディスク容量。CLI では `lmsdeck --disk`|
|L、?|言語の切り替え、ヘルプ|
|r、q|一覧再読込、終了|
|Ctrl+Z|一時停止してシェルに戻る。シェルで `fg` を実行すると同じ画面から再開|

ジョブ制御が有効な対話シェルで利用する。SSH では先に `ssh user@host` でログインし、そこで `lmsdeck` を起動する。停止中も LM Studio は稼働を続ける。外部コマンドの処理中は入力待ちに戻るまで反映されない場合がある。

DISK はファイル容量（10進GB）。CACHE は索引の読み取り専用表示。? は稼働状態不明。LM Studio 起動後に r で再接続する。設定は今回のロードに適用。OpenCodeの設定やモデル既定値は変更しない。

新規ロードではモデルごとの既定値を優先し、未設定なら 4,096 トークン（最大長がそれより小さい場合は最大長）と並列1を初期候補にします。実行前に見積もりを確認する。切替・再設定は会話のキャッシュを失う。通常操作では処理中の解放を拒否するが、別クライアントの同時操作は避ける。ロードコマンド失敗時は旧モデル、ID、長さ、並列数の復元を試す。切断時の復旧保証はないため長時間操作は tmux 内を推奨。

ゴミ箱へは同じ内容のハードリンク先もまとめて移すため、表示されたパスを確認する。追加ファイルや別の量子化が同居している場合は中止する。容量を解放するには別途ゴミ箱を空にする必要がある。削除後は LM Studio の再スキャンが必要な場合がある。

## 追加と更新

新しいモデルや後継の別名モデルは i で名前・URL を入力。新着一覧は作成日時順で、信頼性や品質は未審査。既存モデルの新版は U で配布元を確認する。フォルダ名から推定するので、必要なら owner/repo に書き換える。Enter で公開リポジトリ名を Hugging Face に送信する。標準の 00001-of-00002 形式の分割 GGUF にも対応。認証が必要なモデルは未対応。

索引上の標準配置 owner/repo/file.gguf を対象に、サイズが同じなら SHA-256 も比較する。大きいファイルでは照合に時間がかかる。異なる場合のみ確認後にリビジョンを指定して本体を全分割分取得し、サイズと SHA-256 の一致後に別フォルダに追加する。標準の models 配下のみ対応。旧版の削除やロードの変更はしない。画像アダプタは含まれない。通信や検証に失敗した場合は旧版を利用できる。強制終了後は .lmsdeck-* 内に一時ファイルが残る場合がある。

上部の Disk は保存領域の総容量に対する空き以外の割合。D は選択ファイルの保存先を優先し、不明なら索引の保存先または標準パスを使用する。APFS の空きは共有され、物理ドライブの公称容量とは異なる。

## 端末での表示と入力
横幅102列以上で右に詳細、狭い端末では下に詳細を表示。最小32列×10行、推奨80列×24行以上。? でヘルプ、g / G で先頭・末尾、/ で名前・配布者を絞り込み、Esc で解除。検索中は Enter で確定。
ロード設定では数字で入力、左右キーで長さを半分・倍または並列数を1ずつ変更。Tab で項目移動、Enter で次へ進み、Esc で取り消し。見積もりから完了まで Ratatui 内で表示する。ダウンロードの配布元・量子化版選択と進捗は lms get --select の画面を使用する。

Wired は vm_stat の Pages wired down から得た Mac 全体の固定メモリ。使用メモリ総量やモデル単体の使用量とは異なる。空きはモデル保存先ディスクの空き容量。どちらも10進GBで約3秒おきに再取得。モデルの稼働状況は r で再取得する。

## 再設定と切り替えの比較
p は選択したインスタンスの再設定、s は旧モデルを1件解放して切り替え、e は見積もり専用。比較画面で e を押すと変更案を保持して再編集できる。v で LM Studio の見積もり原文を確認できる。上下キーで末尾まで確認して y で実行。警告時は再確認する。Enter または Esc で実行せずに戻る。

現在と変更後をそれぞれ lms load --estimate-only で算出し、合計と GPU の差を GiB で表示。変更前のモデルも現在の既定値に長さ・並列数を指定して再推定するため、実際の占有量とは差が出る。追加ロード時は変更後の全量を増分とする。差分が不明なら — を表示。Mac の空きと非アクティブ領域の合計から推定増分を引いた値を参考表示する。非アクティブ領域には回収できないページもあり、圧縮・スワップや他プロセスの変動もある。保護設定の残り枠やロード可否を示す値ではない。警告は既存モデルの解放前に取得したもの。保護設定自体は変更しない。

## 処理中のモデルと接続元

w は開いた時点の全モデルの待ち件数と、lsof で確認できる API 接続元を表示する。更新するには一度閉じて再度 w を押す。接続が維持されているだけの場合もある。リクエストとユーザーの対応は取得できない。ローカル接続はプロセス名・PID・OS ユーザー、対応するプロセスが見つからない場合は接続元アドレスを表示する。共有画面では表示内容に注意する。

F は通常の待機チェックを省いて、指定 ID に lms unload を実行する。実行中の生成や他の利用者のリクエストが中断される可能性がある。LM Studio 自体が拒否した場合は失敗を表示する。サーバーやクライアントのプロセスは終了しない。自動ロードが有効な場合、次の要求で再ロードされる場合がある。

## 開発とテスト

CIでは、10言語でローカル、REST v1、REST v0、OpenAI互換の画面を描画します。横幅は32〜160列の各幅、高さは10・14・15・19・20・24行です。端末で同じ表示テストを実行するには `LMSDECK_TEST_ALL_SIZES=1 cargo test --release --locked ui::tests` を使います。

`cargo test --locked` で翻訳の整合性、折り返し、画面幅ごとの表示を確認し、`cargo build --release --locked` でビルドします。APIに関する試験は `python3 api_smoke.py`、各種CLIの探索は `python3 portable_smoke.py` で実行できます。実モデルや本物のトークンは不要です。全手順は[開発ガイド](https://github.com/ecoopnet/lmsdeck#development)にあります。
