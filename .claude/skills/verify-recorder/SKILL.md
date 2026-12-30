---
name: verify-recorder
description: "録音アプリを実際に動かして、録音と画面を確かめる。録音、ファイル、画面に触れる変更のあとで使う。"
---

# 録音アプリを動かして確かめる

操作の一覧は [features/README.md](features/README.md)。変更が触れた機能のファイルを読み、全部の手順を通す。

## Launch

`cargo build -p recorder-app -p recorder-cli`

コマンドは都度終わる。画面は下の helper が起動し、終わると自分で止める。

## Doctor

`target/debug/recorder-cli demo 1 <まだないフォルダー>` が、`mic.wav` と `pc.wav` の2行を同じ長さで出せばよい。

## Drive

- 録音: `recorder-cli record 10 <まだないフォルダー>`。音の設定が前後で同じことも確かめる。Windows の実機だけ。
- 画面: `.claude/skills/verify-recorder/drive-window.sh <証拠の置き場所>`。Linux の仮想画面で、作り物の音を使う。
- 機器: `cargo test -p recorder-capture -- --ignored`。Windows の実機で、何か鳴らしながら。

## Evidence

`verify-out/<日付>/` に、コマンドの出力と画面の画像を置く。git には入らない。
押したあとの画面だけでなく、できた WAV を `recorder-cli check` で読んだ結果も残す。
作り物の音で通ったことを、実機で録れたと書かない。

## Cleanup

helper が自分で起動した画面と仮想画面を止める。証拠は残す。

## Helpers

`drive-window.sh` は `Xvfb`、`xdotool`、`jq`、Noto CJK、ImageMagick の `import` を使う。
