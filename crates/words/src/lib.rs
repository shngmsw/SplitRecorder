//! Every word the app shows, and the only place that can make one. `cargo xtask check` splits
//! each of them into the terms in `terms.tsv` and fails when one is not there.

use std::borrow::Cow;
use std::fmt::{self, Display};

/// What a text is for. Each kind has its own shape, which `xtask/src/words.rs` checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Button,
    Label,
    State,
    Message,
}

/// One text as it is written below, with its `{gaps}`.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub kind: Kind,
    pub name: &'static str,
    pub text: &'static str,
}

/// What a widget accepts. Only this crate can implement it, so a bare string does not compile.
pub trait Words: private::Sealed + Display {
    fn text(&self) -> &str;
}

mod private {
    pub trait Sealed {}
}

macro_rules! kinds {
    ($($(#[$doc:meta])* $kind:ident)*) => {$(
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $kind(Cow<'static, str>);

        impl private::Sealed for $kind {}

        impl Words for $kind {
            fn text(&self) -> &str {
                &self.0
            }
        }

        impl Display for $kind {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl std::error::Error for $kind {}

        impl From<$kind> for String {
            fn from(words: $kind) -> Self {
                words.0.into_owned()
            }
        }
    )*};
}

kinds! {
    /// What a press does.
    Button
    /// The name of a thing or a setting.
    Label
    /// What is going on, in a word or two.
    State
    /// A whole sentence: what went wrong, or a question.
    Message
    /// Not our words: a name, a number, a path, or an error that is already worded.
    Data
}

macro_rules! any_words {
    ($($kind:ident)*) => {$(
        impl From<$kind> for Data {
            fn from(words: $kind) -> Self {
                Self(words.0)
            }
        }
    )*};
}

// For a place that shows now one kind and now another.
any_words! { Button Label State Message }

impl Data {
    pub fn new(data: impl Display) -> Self {
        Self(Cow::Owned(data.to_string()))
    }
}

macro_rules! words {
    ($($kind:ident $name:ident $(($($gap:ident),+))? = $text:literal;)*) => {
        $(words!(@one $kind $name $(($($gap),+))? = $text);)*

        /// For the check.
        pub const ALL: &[Entry] = &[$(Entry {
            kind: Kind::$kind,
            name: stringify!($name),
            text: $text,
        }),*];
    };
    (@one $kind:ident $name:ident = $text:literal) => {
        pub const $name: $kind = $kind(Cow::Borrowed($text));
    };
    (@one $kind:ident $name:ident ($($gap:ident),+) = $text:literal) => {
        pub fn $name($($gap: impl Display),+) -> $kind {
            $kind(Cow::Owned(format!($text)))
        }
    };
}

words! {
    // 録音
    Label DEFAULT_MIC = "既定のマイク";
    Label MISSING_MIC = "未接続のマイク";
    Label MIC = "マイク";
    Label DESKTOP = "デスクトップ音声";
    Label DESKTOP_SHORT = "デスクトップ";
    Button START = "録音開始";
    Button STOP = "録音停止";
    Button STOP_SHORT = "停止";
    Button RETRY = "再試行";
    Label TAKES = "録音一覧";
    Button FOLDER = "保存先を開く";
    Button OPEN_FOLDER = "フォルダーを開く";
    State PREPARING = "準備中";
    State RECORDING = "録音中";
    State SAVING = "保存中";
    State SAVED = "保存しました";
    State SILENT = "無音";
    State WRITE_ERROR = "書き込みエラー";
    State room(time) = "録音可能 {time}";
    State minutes(count) = "約{count}分";
    State hours(count) = "約{count}時間";
    State reconnecting(why) = "再接続中: {why}";
    Message NO_FOLDER = "保存先が見つかりません";
    Message CANNOT_WRITE = "ファイルに書き込めません。空き容量を確認してください。";
    Message short_of_room(time) = "空き容量が不足しています（録音可能 {time}）";
    Message calls_may_be_missing(app) = "{app} の通話は録音できない場合があります";
    Message cut_short(error) = "録音が中断されました: {error}";

    // ウィンドウとシステムトレイ
    Button CLOSE = "閉じる";
    Button MINIMIZE = "最小化";
    Button COMPACT_VIEW = "コンパクト表示";
    Button FULL_VIEW = "元のサイズに戻す";
    Button MENU = "メニュー";
    Button BACK = "戻る";
    Button CANCEL = "キャンセル";
    Button SHOW_WINDOW = "ウィンドウを表示";
    Button OPEN_SAVE_FOLDER = "保存先フォルダーを開く";
    Button QUIT = "終了";

    // 設定
    Button SETTINGS = "設定";
    Label SAVE_FOLDER = "保存先フォルダー";
    Button CHANGE = "変更";
    Button OPEN = "開く";
    Label FORMAT = "ファイル形式";
    Label ALSO_MIX = "ミックスも保存";
    Label TRANSCRIPT = "文字起こし";
    Button AUTOMATIC = "自動";
    Button GPU = "GPU";
    Button CPU = "CPU";
    Button recommended(name) = "{name}（推奨）";
    Label seconds(processor, count) = "{processor}: {count} 秒";
    Label SHORTCUT = "録音開始／停止のショートカット";
    Label NONE = "なし";
    Button CLEAR = "クリア";
    Label ON_CLOSE = "ウィンドウを閉じるときの動作";
    Button ASK_EVERY_TIME = "毎回確認";
    Button STAY_IN_TRAY = "システムトレイに格納";
    Button STOP_AND_QUIT = "停止して終了";
    Label UPDATES = "更新";
    Label CHECK_FOR_UPDATES = "起動時に更新を確認";
    Label version(number) = "バージョン {number}";
    Message PRESS_KEYS = "キーを押してください";
    Message KEYS_ARE_TAKEN = "他のアプリで使用中です";
    Message STOP_AND_QUIT_QUESTION = "録音を停止して終了しますか？";
    Message CANNOT_SAVE_SETTINGS = "設定を保存できません";

    // 録音一覧
    Button PLAY = "再生";
    Button PAUSE = "一時停止";
    Button RENAME = "名前を変更";
    Button MAKE_MIX = "ミックスを作成";
    Button DELETE = "削除";
    Button convert_to(format) = "{format} に変換";
    State WAITING_TO_CONVERT = "変換待ち";
    State converting(percent) = "変換中 {percent}%";
    Message CANNOT_CONVERT = "変換できません";
    Message CANNOT_RECYCLE = "ごみ箱に移動できません";
    Message BAD_NAME = "この名前は使用できません";
    Message NAME_EXISTS = "この名前は既に使用されています";
    Message CANNOT_RENAME = "名前を変更できません";

    // 文字起こし
    Button TRANSCRIBE = "文字起こしを開始";
    Button TRANSCRIBE_NOW = "文字起こし";
    Button OPEN_TRANSCRIPT = "文字起こしを開く";
    Button CANCEL_TRANSCRIPT = "文字起こしをキャンセル";
    Button DOWNLOAD = "ダウンロード";
    Message MODEL_NEEDED = "音声認識モデルをダウンロードしますか？";
    Label megabytes(count) = "サイズ: {count} MB";
    State WAITING_TO_TRANSCRIBE = "文字起こし待ち";
    State transcribing(percent) = "文字起こし中 {percent}%";
    State transcribed(time, processor) = "文字起こし {time}（{processor}）";
    State downloading_model(percent) = "モデルをダウンロード中 {percent}%";
    Message NO_SPEECH = "発話が検出されませんでした";
    Message CANNOT_TRANSCRIBE = "文字起こしに失敗しました";
    Message CANNOT_LOAD_MODEL = "モデルを読み込めません";
    Message NO_TRANSCRIBER = "transcribe フォルダーが見つかりません";

    // 更新
    Button UPDATE = "今すぐ更新";
    Message new_version(number) = "新しいバージョン {number} があります";
    State downloading_update(percent) = "更新をダウンロード中 {percent}%";
    State INSTALLING = "インストール中";
    Message CANNOT_UPDATE = "更新できません";
    Message NOT_SIGNED = "更新の署名が正しくありません";

    // エラー
    Message because(what, error) = "{what}: {error}";
    Message cannot_open(what, error) = "{what} を開けません: {error}";
    Message cannot_open_input(track, error) = "{track}を開けません: {error}";
    Message differs(file) = "ファイルの検証に失敗しました: {file}";
    Message CANNOT_MAKE_FOLDER = "保存先フォルダーを作成できません";
    Message CANNOT_MAKE_FILE = "ファイルを作成できません";
    Message CANNOT_WRITE_FILE = "ファイルに書き込めません";
    Message CANNOT_OPEN_FOLDER = "フォルダーを開けません";
    Message NO_FILES = "録音ファイルが見つかりません";
    Message FOREIGN_FILE = "未対応のファイル形式です";
    Message NO_MP3 = "MP3 を使用できません";
    Message RECORDING_FAILED = "録音中にエラーが発生しました";
    Message CONVERSION_FAILED = "変換中にエラーが発生しました";
    Message SAVING_FAILED = "保存中にエラーが発生しました";
    Message CANCELLED = "キャンセルしました";
    Message NO_CONNECTION = "サーバーに接続できません。インターネット接続を確認してください。";
    Message BROKEN_DOWNLOAD = "ダウンロードしたファイルが破損しています";
    Message CANNOT_UNPACK = "ファイルを展開できません";
    Message CANNOT_REPLACE = "ファイルを更新できません";

    // オーディオデバイス
    Message NO_ANSWER = "オーディオデバイスが応答しません。接続を確認してください。";
    Message NO_SOUND_SYSTEM = "Windows のオーディオを使用できません";
    Message NO_DEVICES = "オーディオデバイスが見つかりません";
    Message CANNOT_LIST_DEVICES = "オーディオデバイスの一覧を取得できません";
    Message CANNOT_LIST_APPS = "アプリの一覧を取得できません";
    Message MIC_NOT_FOUND = "選択したマイクが見つかりません";
    Message CANNOT_OPEN_DEVICE = "オーディオデバイスを開けません";
    Message CANNOT_READ_DEVICE = "オーディオデバイスの情報を取得できません";
    Message NO_OUTPUT = "再生デバイスが見つかりません";
    Message NO_DEFAULT_DEVICE = "既定のデバイスが見つかりません";
    Message DEFAULT_CHANGED = "既定のデバイスが変更されました";
    Message DEVICE_LOST = "オーディオデバイスが切断されました";
    Message CANNOT_START = "録音を開始できません";
    Message CANNOT_PLAY = "再生できません";
    Message CANNOT_RECORD_APP = "選択したアプリの音声を録音できません";
    Message ONLY_ON_WINDOWS = "この OS ではサポートされていません";
}

/// From 0 to 1, as whole percent that never say 100 too early.
pub fn percent(part: f32) -> u32 {
    (part.clamp(0.0, 1.0) * 100.0) as u32
}
