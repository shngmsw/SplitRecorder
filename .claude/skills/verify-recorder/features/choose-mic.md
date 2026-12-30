# マイクを選ぶ

## Sub-features

- 「Windows の既定のマイク」は、録音中に既定が変わっても付いていく。
- 選んだマイクは次に開いたときも選ばれている。

## How to get to it (user POV)

ウィンドウの一番上の一覧。一覧は開くたびに読み直す。

## Driving it with recorder-cli

1. `recorder-cli mics` が、Windows の設定にある入力機器を全部出す。
2. `recorder-cli record 5 <フォルダー> <番号>` で、既定でないマイクの声が `mic.wav` に入る。
3. 画面でマイクを選び、閉じて開き直しても同じマイクが出る。

## Gotchas

- `--demo` の一覧は作り物の名前で、選んでも覚えない。3 は実機だけ。
