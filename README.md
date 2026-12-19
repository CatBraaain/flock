# flock

`flock` は、Windows、Linux、macOS で使える Rust 製の CLI。同じロックファイルを指定してコマンドを実行すると、複数のスクリプトが同じデータを同時に更新するのを防げる。

## ダウンロード

[GitHub Releases](https://github.com/CatBraaain/flock/releases/latest) から環境に合うファイルをダウンロードする。Linux と macOS では、ダウンロード先で次のコマンドを実行し、`flock` という名前で実行権限を付ける。

| 環境 | ファイル | ダウンロード後の操作 |
| --- | --- | --- |
| Windows x64 | `flock.exe` | そのまま実行できる |
| Linux x64 | `flock-linux-x86_64` | `install -m 755 flock-linux-x86_64 ./flock` |
| macOS ARM64 | `flock-macos-aarch64` | `install -m 755 flock-macos-aarch64 ./flock` |

## 使用例

同じ Git リポジトリで `git fetch` が重複しないようにする例。リポジトリのルートから実行し、`flock` のパスは実行ファイルの配置先に合わせる。

- Windows: `.\flock.exe -n .git/fetch.lock git fetch`
- Linux、macOS: `./flock -n .git/fetch.lock git fetch`

別の `flock` が同じファイルを排他ロックしていれば、`-n` は `git fetch` を起動せずに終了コード `1` を返す。`-n` を省くとロックが空くまで待つ。実行後にロックファイルが残っていても、次の実行のために削除する必要はない。

共有ロック、待ち時間、終了コードの指定は[仕様書](SPEC.md#呼び出し方)を参照。
