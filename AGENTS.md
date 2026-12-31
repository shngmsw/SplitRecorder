# 録音アプリ

マイクの音とPCで鳴っている音を、別々の WAV に録る Windows アプリ。

変更したら `cargo xtask check` を通す。CI も同じコマンドだけを実行する。
画面や録音に触れた変更は、続けて `.claude/skills/verify-recorder/SKILL.md` で実際に動かす。
配布する ZIP は `packaging/windows/package.sh` で組み立てる。GitHub の Release も同じものを使い、説明文は `docs/releases` から取る。
Cargo.toml のバージョンがまだ公開されていなければ、main の CI が通ったあとに Release が自動で公開する。

## 置き場所

| 場所 | 役割 |
| --- | --- |
| crates/words | 画面に出る言葉（`rule:words-live-in-one-file`） |
| crates/core | 時刻合わせ、ファイル、録音の進行。OS の音声機能に依存しない（`rule:layers`） |
| crates/capture | Windows の音声機能を呼ぶただ一つの場所。録音、再生、MP3（`rule:layers`） |
| crates/online | 通信をするただ一つの場所。モデルと新しいバージョンを受け取る（`rule:layers`） |
| crates/system | 音声のほかに Windows を呼ぶただ一つの場所。システムトレイ、ショートカット、スリープ、空き容量、ごみ箱（`rule:layers`） |
| crates/transcriber | 文字起こしをするプログラム。app とは別に動く（`rule:layers`） |
| crates/cli | 確認用のコマンド。app と同じ録音処理を使う（`rule:layers`） |
| crates/app | 画面（`rule:layers`） |
| xtask | 検査。検査の追加もここ（`rule:rule-table`） |

## 守ることと、それを止める検査

| 守ること | 検査 |
| --- | --- |
| 使う人の音の設定を変えない | `rule:never-changes-sound-settings` `test:opening_the_devices_changes_no_sound_setting` |
| トラックはマイクとPCの2つだけで、取り違えない | `type:Track` `type:Inputs` |
| 音の機器ごとに時計がずれても、2本はそろう | `test:tracks_stay_lined_up_when_the_sound_cards_disagree_about_time` |
| 音が鳴らない時間があっても、後ろはずれない | `test:a_quiet_pc_does_not_shift_what_comes_after` |
| 途中で落ちても、失うのは2秒まで | `test:a_crash_loses_at_most_two_seconds_and_the_tracks_still_line_up` |
| 通話として鳴る音も録る。機器が増えたり抜けたりしても続ける | `test:a_call_on_the_headset_joins_the_music_on_the_speaker` |
| 元の WAV は、変換したファイルを読み戻して一致したあとにだけ消す | `test:flac_keeps_every_sample_and_only_then_replaces_the_wav` `test:a_conversion_that_fails_or_is_stopped_leaves_the_recording_alone` |
| ミックスは音割れさせない | `test:the_mix_holds_both_tracks_without_distortion` |
| このアプリの録音でないフォルダーには触らない | `test:the_list_has_takes_and_nothing_else` |
| 名前を変えても、ほかの録音を上書きしない | `test:a_new_name_never_replaces_another_take` |
| 選んだアプリは、音を鳴らす手伝いのプロセスごと録る。ほかのアプリは入れない | `test:the_helper_of_a_browser_leads_to_the_browser` `test:an_id_that_was_given_away_again_is_not_a_parent` |
| 録る前は何も書かず、押した瞬間からの音だけを録る | `test:only_what_is_heard_after_the_button_is_in_the_files` |
| ファイルを作る間に話しても、頭が欠けない | `test:a_slow_disk_does_not_cost_the_first_words` |
| 停止したあと、文字起こし、次の録音、再生、設定は1回で、名前の変更とフォルダーは2回で届く | `test:everything_after_a_take_is_as_near_as_promised` `test:the_question_about_the_model_leads_back_to_the_list` |
| 隠れているときに始めた録音は、コンパクト表示から1回で文字起こしできる | `test:a_take_from_the_notification_area_is_transcribed_in_the_strip` |
| 声の無い録音では、空の文字起こしを作らずに知らせる。失敗とは分ける | `test:a_take_without_speech_gets_no_empty_transcript` `test:takes_are_written_down_in_order_and_only_after_the_recording` |
| Esc は前の画面に戻るだけで、録音もアプリも終わらせない | `test:esc_leads_back_and_ends_nothing` |
| 録音が途中で終わったら、理由と残ったファイルを見せる | `test:a_take_that_was_cut_short_is_in_the_list_with_the_reason` |
| 録音が多くても画面が小さくても、ボタンが画面の外に出ない | `test:many_takes_and_a_small_screen_leave_every_button_in_reach` |
| 停止すると機器を閉じる。ウィンドウを閉じている間は開かない | `test:closing_the_app_or_stopping_lets_go_of_the_devices` |
| 前の録音を上書きしない | `test:an_existing_take_is_never_overwritten` |
| マイクが抜けても録音を続ける | `test:an_unplugged_headset_comes_back_into_the_same_file` |
| 録音中は、PCを自動でスリープさせない | `test:windows_agrees_to_stay_awake` |
| 機器のドライバーが応答しなくても、8秒で知らせる | `test:a_device_that_never_answers_does_not_hold_up_the_message` |
| 録音中に切れた機器が応答しなくても、停止すると保存が終わる | `test:a_device_that_never_comes_back_does_not_hold_up_the_end_of_a_take` |
| 再生の機器が応答しなくても、画面は止まらない | `test:a_speaker_that_never_opens_does_not_hold_up_the_window_or_the_files` |
| 設定ファイルが壊れていても開ける | `test:settings_come_back_as_they_were_left` |
| 2つ同時に動かさない | `test:a_second_start_shows_the_first_app_instead` |
| 落ちる書き方をしない | `lint:unwrap_used` `lint:expect_used` `lint:panic` `lint:indexing_slicing` |
| 検査を黙って外さない | `lint:allow_attributes` `lint:ignore_without_reason` |
| 色と書体は、画面の crate の look.rs だけに書く | `rule:one-look` |
| アプリの名前は、画面の crate の Cargo.toml にある bin の名前と README だけに書く | `rule:one-name` |
| 画面の言葉は crates/words/src/lib.rs だけに書き、terms.tsv にある実在のソフトの語だけで作る | `rule:words-live-in-one-file` `rule:words-are-real` `type:Words` `test:every_wording_that_was_ever_sent_back_is_refused` |
| 受け取ったファイルは、あらかじめ決まった中身と一致したときだけ使う | `test:a_file_that_is_not_the_expected_one_is_thrown_away` `test:the_model_is_there_only_when_all_of_it_is` |
| 配布する人の鍵で署名した新しいバージョンだけを入れる | `test:only_what_the_owner_signed_is_installed` `test:the_app_can_read_its_key_and_refuses_what_another_key_signed` `test:the_same_or_an_older_version_is_no_update` `test:only_the_key_that_the_app_trusts_signs_a_version` |
| 更新のあと、前のアプリが終わりしだい新しいほうが起動する | `test:a_name_is_free_again_when_its_owner_ends_even_for_an_app_that_asked_before` |
| 更新が途中で失敗したら、前のバージョンに戻し、新しいファイルも残さない | `test:an_update_that_fails_half_way_leaves_the_old_version` |
| GPU は、測って速く、文章も合っているときだけ推奨にする | `test:the_gpu_is_recommended_only_when_it_is_faster_and_right` |
| 録音している間は、新しい文字起こしを始めない | `test:takes_are_written_down_in_order_and_only_after_the_recording` |
| 公開してはいけないアドレスを載せない | `rule:safe-to-publish` |

同じ指摘を2回受けたら、文章で書き足さずに検査を足し、この表に1行加える。
