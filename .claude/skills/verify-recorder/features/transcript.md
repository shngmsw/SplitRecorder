# 文字起こしをする

## Sub-features

- 録音一覧の「文字起こし」で始まり、「文字起こし中 40%　GPU　0:12」と出る。終わると「文字起こし 0:31（GPU）」と出て、
  ボタンが「文字起こしを開く」に変わる。時間はアプリを終了するまで残る。
- 変換中に押すと、変換が終わってから始まる。
- 話し声が無いと「発話が検出されませんでした」と出て、`transcript.txt` はできない。
- モデルが無いときは、ダウンロードするかを聞く。途中で切れても続きから受け取る。
- GPU があれば、最初の文字起こしで CPU と時間を比べ、速いほうを使う。設定の「文字起こし」で選べて、
  速いほうに「（推奨）」が付き、比べた秒数が出る。GPU が途中で止まったら、CPU で最初からやり直す。
- 途中でキャンセルできる。録音中は新しく始めない。アプリを終了すると文字起こしも止まる。

## How to get to it (user POV)

録音一覧の行のボタン。裏に隠れた状態から録音したときは、コンパクト表示のボタン。

## Driving it with drive-window.sh and recorder-cli

1. `drive-window.sh` を通し、`13-model` を見る。
2. 声の入った録音を保存先に置き、アプリを `--demo` 付きで開いて文字起こしをする。`transcript.txt` の時刻と
   話した側が、録音と合うことを見る。
3. GPU の無い Linux では、llvmpipe（mesa-vulkan-drivers）を GPU の代わりにする。`--features recorder-transcriber/gpu` で
   ビルドし、`GGML_VK_VISIBLE_DEVICES=0` を付けて開く。とても遅いので CPU が推奨になる。
4. モデルのフォルダーの `speed.txt` の `recommended` を `gpu` に変えて文字起こしを始め、`transcribe write gpu` を
   `pkill` で落とす。CPU で終わりまで進み、`speed.txt` が `cpu` に変わることを見る。

## Gotchas

- モデルを受け取るには、`--demo` でも約530 MB の空きが要る。
- `transcribe.exe` は、アプリの隣の `transcribe` フォルダーに DLL と一緒に置く。
