# 録音中の異常を知る

## Sub-features

- マイクが抜けると赤い「無音」で知らせ、戻るまで無音で録り続ける。
- ファイルに書けなくなると知らせる。

## How to get to it (user POV)

録音中にUSBマイクを抜く。

## Driving it with cargo test and a real device

1. `cargo test -p recorder-core --test recording`。
2. 実機で録音中にUSBマイクを抜き、10秒後に挿す。赤い文字が出て消え、2本の長さが同じこと。

## Gotchas

- 「既定のマイク」では、抜くと別のマイクに切り替わる。赤い文字は一瞬で消えてよい。
