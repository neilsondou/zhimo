//! 知默前端 · 纯暗色三列流（Orb → 信息流 → 对话）
//! 规范：零彩色、零阴影、1px 描边、三级圆角、胶囊交互元素。

use dioxus::document;
use dioxus::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

fn main() {
    if current_window_is_splash() {
        dioxus::launch(SplashApp);
    } else {
        dioxus::launch(App);
    }
}

/// splash 与主界面共用同一份前端包，按窗口 label 区分视图（C-STARTUP@1）。
#[cfg(target_arch = "wasm32")]
fn current_window_is_splash() -> bool {
    // 浏览器预览用：?splash=1 强制显示启动页。
    if js_sys::eval("location.search.indexOf('splash=1')>=0")
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return true;
    }
    // Tauri 2 的 Window 对象用 label 属性；旧版/兼容层才有 getLabel()。
    // 再兜底读 __TAURI_INTERNALS__，避免 splash 误渲染成主界面。
    let by_label = js_sys::eval(
        "(function(){try{\
         var w=window.__TAURI__.window.getCurrentWindow();\
         var l=(w&&(w.label||(w.getLabel&&w.getLabel())))||'';\
         if(l)return l==='splash';\
         }catch(e){}\
         try{return window.__TAURI_INTERNALS__.metadata.currentWindow.label==='splash';}catch(e){return false;}})()",
    )
    .ok()
    .and_then(|v| v.as_bool())
    .unwrap_or(false);
    if by_label {
        return true;
    }
    // 最后兜底：splash 固定 400px，主窗口 minWidth=960，不会误判。
    js_sys::eval("window.innerWidth <= 480")
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

#[cfg(not(target_arch = "wasm32"))]
fn current_window_is_splash() -> bool {
    false
}

fn font_face_css() -> String {
    let inter400 = asset!("/assets/fonts/inter-latin-400-normal.woff2");
    let inter500 = asset!("/assets/fonts/inter-latin-500-normal.woff2");
    let inter600 = asset!("/assets/fonts/inter-latin-600-normal.woff2");
    let mono400 = asset!("/assets/fonts/jetbrains-mono-latin-400-normal.woff2");
    let mono500 = asset!("/assets/fonts/jetbrains-mono-latin-500-normal.woff2");
    format!(
        "@font-face{{font-family:Inter;font-style:normal;font-weight:400;font-display:swap;src:url(\"{inter400}\") format(\"woff2\")}}\
         @font-face{{font-family:Inter;font-style:normal;font-weight:500;font-display:swap;src:url(\"{inter500}\") format(\"woff2\")}}\
         @font-face{{font-family:Inter;font-style:normal;font-weight:600;font-display:swap;src:url(\"{inter600}\") format(\"woff2\")}}\
         @font-face{{font-family:\"JetBrains Mono\";font-style:normal;font-weight:400;font-display:swap;src:url(\"{mono400}\") format(\"woff2\")}}\
         @font-face{{font-family:\"JetBrains Mono\";font-style:normal;font-weight:500;font-display:swap;src:url(\"{mono500}\") format(\"woff2\")}}"
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    Zh,
    En,
    Ja,
}

impl Lang {
    fn code(self) -> &'static str {
        match self {
            Self::Zh => "zh",
            Self::En => "en",
            Self::Ja => "ja",
        }
    }

    fn from_code(value: &str) -> Self {
        match value {
            "en" => Self::En,
            "ja" => Self::Ja,
            _ => Self::Zh,
        }
    }
}

/// (key, 简体中文, English, 日本語)
static I18N: &[(&str, &str, &str, &str)] = &[
    ("workbench", "工作台", "Workbench", "ワークベンチ"),
    ("appearance", "外观", "Appearance", "外観"),
    ("theme", "主题", "Theme", "テーマ"),
    ("dark", "深色", "Dark", "ダーク"),
    ("light", "浅色", "Light", "ライト"),
    ("language", "语言", "Language", "言語"),
    ("diagnostics", "诊断", "Diagnostics", "診断"),
    ("startup_logs", "启动日志", "Startup logs", "起動ログ"),
    ("open_logs", "打开日志目录", "Open log folder", "ログフォルダを開く"),
    ("voice", "语音", "Voice", "音声"),
    ("wake", "语音唤醒", "Wake word", "音声ウェイク"),
    ("wake_word", "唤醒词", "Wake word", "ウェイクワード"),
    ("save", "保存", "Save", "保存"),
    ("speaker", "声纹", "Speaker ID", "話者識別"),
    ("speaker_enable", "声纹识别", "Speaker recognition", "話者認識"),
    ("name", "称呼", "Name", "名前"),
    ("enroll", "录入", "Enroll", "登録"),
    ("tts", "语音合成", "Speech synthesis", "音声合成"),
    ("tts_speed", "语速", "Speed", "話速"),
    ("save_speed", "保存语速", "Save speed", "話速を保存"),
    ("speed_hint", "0.8 – 1.6，默认 1.15", "0.8 – 1.6, default 1.15", "0.8 – 1.6、既定 1.15"),
    ("agent", "Agent", "Agent", "エージェント"),
    ("local_agent", "本地 Agent（开机自启）", "Local agent (autostart)", "ローカルAgent（自動起動）"),
    ("network", "网络状态", "Network", "ネットワーク"),
    ("online", "在线", "Online", "オンライン"),
    ("offline", "离线", "Offline", "オフライン"),
    ("skills_mcp", "Skills / MCP", "Skills / MCP", "Skills / MCP"),
    ("collapse", "收起 ▴", "Collapse ▴", "閉じる ▴"),
    ("expand", "展开 ▾", "Expand ▾", "開く ▾"),
    ("skills_auto", "Skills（自动调用）", "Skills (auto)", "Skills（自動）"),
    ("mcp_servers", "MCP 服务器", "MCP servers", "MCPサーバー"),
    ("remove", "移除", "Remove", "削除"),
    ("command", "命令", "Command", "コマンド"),
    ("args", "参数（空格分隔）", "Arguments (space-separated)", "引数（スペース区切り）"),
    ("add", "添加", "Add", "追加"),
    ("model_tools", "模型与工具", "Model & tools", "モデルとツール"),
    ("base_model", "基础聊天模型", "Base chat model", "基本チャットモデル"),
    ("model_hint", "从 models/ 自动扫描 GGUF；仅做文件头与类型检查，不实际试跑。", "Scans GGUF under models/; header/type check only, no trial run.", "models/ の GGUF を自動走査。ヘッダーと種類のみ確認します。"),
    ("current", "当前", "Active", "使用中"),
    ("use_model", "选用", "Use", "使用"),
    ("unsupported", "不支持", "Unsupported", "非対応"),
    ("custom_path", "自定义 GGUF 路径", "Custom GGUF path", "カスタム GGUF パス"),
    ("apply", "应用", "Apply", "適用"),
    ("default", "默认", "Default", "既定"),
    ("advisor", "在线顾问模型", "Online advisor", "オンライン顧問"),
    ("api_base", "API 地址", "API base", "API アドレス"),
    ("api_model", "模型名", "Model name", "モデル名"),
    ("test", "测试连接", "Test connection", "接続テスト"),
    ("weather", "天气工具（联网）", "Weather (online)", "天気（オンライン）"),
    ("search", "搜索工具（联网）", "Search (online)", "検索（オンライン）"),
    ("on", "开", "On", "オン"),
    ("off", "关", "Off", "オフ"),
    ("new_todo", "新待办…", "New todo…", "新しいToDo…"),
    ("reminder", "提醒时间（可选）", "Reminder (optional)", "リマインダー（任意）"),
    ("todos", "待办", "Todos", "ToDo"),
    ("edit", "编辑", "Edit", "編集"),
    ("done", "完成", "Done", "完了"),
    ("delete", "删除", "Delete", "削除"),
    ("todo_content", "待办内容", "Todo content", "ToDo内容"),
    ("cancel", "取消", "Cancel", "キャンセル"),
    ("alarms", "日程", "Schedule", "スケジュール"),
    ("alarm_content", "日程内容", "Schedule item", "予定内容"),
    ("choose_datetime", "选择日期时间", "Choose date & time", "日時を選択"),
    ("add_alarm", "添加日程", "Add schedule", "予定を追加"),
    ("save_changes", "保存修改", "Save changes", "変更を保存"),
    ("local_control", "本地控制", "Local access", "ローカルアクセス"),
    ("local_hint", "只允许访问白名单目录；写入与打开需要逐次确认。", "Whitelisted folders only; writes and opens require confirmation.", "許可フォルダのみ。書き込みと開くには毎回確認します。"),
    ("roots", "白名单目录，用分号分隔", "Whitelisted folders (semicolon)", "許可フォルダ（セミコロン区切り）"),
    ("save_roots", "保存目录", "Save folders", "フォルダを保存"),
    ("path", "文件路径（相对白名单目录或绝对路径）", "File path (relative or absolute)", "ファイルパス"),
    ("write_content", "写入内容…", "Content to write…", "書き込む内容…"),
    ("read", "读取", "Read", "読み込み"),
    ("write", "写入…", "Write…", "書き込み…"),
    ("open", "打开…", "Open…", "開く…"),
    ("close", "关闭", "Close", "閉じる"),
    ("empty_chat", "新对话", "New conversation", "新しい会話"),
    ("composer", "说点什么…", "Say something…", "何か話して…"),
    ("send", "发送", "Send", "送信"),
    ("interrupt_send", "打断并发送新消息", "Interrupt and send", "中断して送信"),
    ("voice_chat", "语音聊天", "Voice chat", "音声チャット"),
    ("start_voice", "开启语音聊天", "Start voice chat", "音声チャットを開始"),
    ("stop_voice", "退出语音模式", "Exit voice mode", "音声モードを終了"),
    ("cancel_loading", "取消加载", "Cancel loading", "読み込みを中止"),
    ("exit_voice", "退出语音", "Exit voice", "音声を終了"),
    ("new_chat", "新建对话", "New conversation", "新しい会話"),
    ("clear_home", "清空主页对话", "Clear home chat", "ホーム会話を消去"),
    ("archive", "归档", "Archive", "アーカイブ"),
    ("minimize", "最小化", "Minimize", "最小化"),
    ("maximize", "最大化", "Maximize", "最大化"),
    ("close_window", "关闭", "Close", "閉じる"),
];

fn tr<'a>(lang: Lang, key: &'a str) -> &'a str {
    let Some(row) = I18N.iter().find(|row| row.0 == key) else { return key };
    match lang {
        Lang::Zh => row.1,
        Lang::En => row.2,
        Lang::Ja => row.3,
    }
}

#[derive(Clone, PartialEq)]
struct TickerLine {
    text: String,
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Msg {
    text: String,
    user: bool,
    bc: bool,
    think: Option<String>,
}

#[derive(Clone, PartialEq, serde::Deserialize)]
struct SessionInfo {
    id: String,
    title: String,
    summary: String,
    created_at: i64,
    updated_at: i64,
    /// 数据库里是否已有消息；旧数据/浏览器预览缺省为 false。
    #[serde(default)]
    has_messages: bool,
}

#[cfg(target_arch = "wasm32")]
async fn call_session(method: &str, args: &[wasm_bindgen::JsValue]) -> Result<wasm_bindgen::JsValue, String> {
    let global = js_sys::global();
    let api = js_sys::Reflect::get(&global, &wasm_bindgen::JsValue::from_str("__zhimoSessionApi"))
        .map_err(|e| format!("{e:?}"))?;
    let func = js_sys::Reflect::get(&api, &wasm_bindgen::JsValue::from_str(method))
        .map_err(|e| format!("{e:?}"))?
        .dyn_into::<js_sys::Function>()
        .map_err(|e| format!("{e:?}"))?;
    let values = js_sys::Array::new();
    for arg in args {
        values.push(arg);
    }
    let promise = js_sys::Reflect::apply(&func, &wasm_bindgen::JsValue::UNDEFINED, &values)
        .map_err(|e| format!("{e:?}"))?
        .dyn_into::<js_sys::Promise>()
        .map_err(|e| format!("{e:?}"))?;
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|e| format!("{e:?}"))
}

#[cfg(target_arch = "wasm32")]
fn parse_session_json<T: serde::de::DeserializeOwned>(value: wasm_bindgen::JsValue) -> Result<T, String> {
    let text = value.as_string().ok_or("会话返回格式错误")?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

#[cfg(target_arch = "wasm32")]
async fn wait_session_api() {
    if let Ok(value) = js_sys::eval(
        "new Promise(function(res){var n=0;var t=setInterval(function(){\
         if(window.__zhimoSessionApi){clearInterval(t);res(true)}\
         else if(++n>100){clearInterval(t);res(false)}},50)})",
    ) {
        if let Ok(promise) = value.dyn_into::<js_sys::Promise>() {
            let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
        }
    }
}

#[cfg(target_arch = "wasm32")]
async fn ui_list_sessions() -> Result<Vec<SessionInfo>, String> {
    parse_session_json(call_session("list", &[]).await?)
}

#[cfg(target_arch = "wasm32")]
async fn ui_create_session() -> Result<SessionInfo, String> {
    parse_session_json(call_session("create", &[]).await?)
}

#[cfg(target_arch = "wasm32")]
async fn ui_ensure_home_session(greeting: &str) -> Result<SessionInfo, String> {
    use wasm_bindgen::prelude::*;
    let promise = js_sys::eval(&format!(
        "window.__TAURI__.core.invoke('ensure_home_session', {{ greeting: {} }})",
        serde_json::to_string(greeting).unwrap_or_default()
    ))
    .map_err(|e| format!("{e:?}"))?
    .dyn_into::<js_sys::Promise>()
    .map_err(|e| format!("{e:?}"))?;
    let value = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|e| format!("{e:?}"))?;
    serde_json::from_str(&js_sys::JSON::stringify(&value).unwrap_or_default().as_string().unwrap_or_default())
        .map_err(|e| e.to_string())
}

#[cfg(target_arch = "wasm32")]
async fn ui_speaker_enroll(name: &str) -> Result<serde_json::Value, String> {
    use wasm_bindgen::prelude::*;
    let promise = js_sys::eval(&format!(
        "window.__TAURI__.core.invoke('speaker_enroll', {{ name: {} }})",
        serde_json::to_string(name).unwrap_or_default()
    ))
    .map_err(|e| format!("{e:?}"))?
    .dyn_into::<js_sys::Promise>()
    .map_err(|e| format!("{e:?}"))?;
    let value = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let text = js_sys::JSON::stringify(&value)
        .map_err(|e| format!("{e:?}"))?
        .as_string()
        .unwrap_or_default();
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

#[cfg(target_arch = "wasm32")]
async fn ui_speaker_status() -> serde_json::Value {
    use wasm_bindgen::prelude::*;
    let Ok(p) = js_sys::eval("window.__TAURI__.core.invoke('speaker_status', {})") else {
        return serde_json::json!({});
    };
    let Ok(p) = p.dyn_into::<js_sys::Promise>() else { return serde_json::json!({}) };
    let Ok(v) = wasm_bindgen_futures::JsFuture::from(p).await else { return serde_json::json!({}) };
    let Ok(s) = js_sys::JSON::stringify(&v) else { return serde_json::json!({}) };
    serde_json::from_str(&String::from(s)).unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
async fn ui_speaker_remove(id: i64) -> Result<(), String> {
    use wasm_bindgen::prelude::*;
    let payload = serde_json::json!({ "id": id });
    let promise = js_sys::eval(&format!("window.__TAURI__.core.invoke('speaker_remove', {payload})"))
        .map_err(js_error_text)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error_text)?;
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(js_error_text)
}

#[cfg(target_arch = "wasm32")]
async fn ui_speaker_set_enabled(on: bool) -> Result<(), String> {
    use wasm_bindgen::prelude::*;
    let payload = serde_json::json!({ "on": on });
    let promise = js_sys::eval(&format!("window.__TAURI__.core.invoke('speaker_set_enabled', {payload})"))
        .map_err(js_error_text)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error_text)?;
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(js_error_text)
}

#[cfg(target_arch = "wasm32")]
async fn ui_api_test(base: &str, key: &str, model: &str) -> Result<String, String> {
    use wasm_bindgen::prelude::*;
    let args = serde_json::json!({ "base": base, "key": key, "model": model }).to_string();
    let promise = js_sys::eval(&format!("window.__TAURI__.core.invoke('api_test', {args})"))
        .map_err(|e| format!("{e:?}"))?
        .dyn_into::<js_sys::Promise>()
        .map_err(|e| format!("{e:?}"))?;
    let value = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|e| format!("{e:?}"))?;
    value.as_string().ok_or_else(|| "无返回".to_string())
}

#[cfg(target_arch = "wasm32")]
async fn ui_agent_status() -> (bool, bool) {
    use wasm_bindgen::prelude::*;
    let Ok(p) = js_sys::eval("window.__TAURI__.core.invoke('agent_status', {})") else { return (true, false) };
    let Ok(p) = p.dyn_into::<js_sys::Promise>() else { return (true, false) };
    let Ok(v) = wasm_bindgen_futures::JsFuture::from(p).await else { return (true, false) };
    let en = js_sys::Reflect::get(&v, &JsValue::from_str("enabled")).ok().and_then(|x| x.as_bool()).unwrap_or(true);
    let on = js_sys::Reflect::get(&v, &JsValue::from_str("online")).ok().and_then(|x| x.as_bool()).unwrap_or(false);
    (en, on)
}

#[cfg(target_arch = "wasm32")]
fn ui_interrupt() {
    let _ = js_sys::eval("window.__TAURI__.core.invoke('interrupt_reply', {})");
}

#[cfg(not(target_arch = "wasm32"))]
fn ui_interrupt() {}

#[cfg(target_arch = "wasm32")]
fn ui_agent_set(on: bool) {
    let _ = js_sys::eval(&format!("window.__TAURI__.core.invoke('agent_set_enabled', {{ on: {} }})", on));
}

#[cfg(target_arch = "wasm32")]
async fn ui_json_list(cmd: &str) -> Vec<serde_json::Value> {
    use wasm_bindgen::prelude::*;
    let Ok(p) = js_sys::eval(&format!("window.__TAURI__.core.invoke('{cmd}', {{}})")) else { return Vec::new() };
    let Ok(p) = p.dyn_into::<js_sys::Promise>() else { return Vec::new() };
    let Ok(v) = wasm_bindgen_futures::JsFuture::from(p).await else { return Vec::new() };
    let Ok(s) = js_sys::JSON::stringify(&v) else { return Vec::new() };
    serde_json::from_str(&String::from(s)).unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
fn ui_mcp_add(name: &str, command: &str, args: &str) {
    let argv: Vec<String> = args.split_whitespace().map(String::from).collect();
    let payload = serde_json::json!({ "name": name, "command": command, "args": argv });
    let _ = js_sys::eval(&format!("window.__TAURI__.core.invoke('mcp_add', {payload})"));
}

#[cfg(target_arch = "wasm32")]
fn ui_mcp_remove(name: &str) {
    let payload = serde_json::json!({ "name": name });
    let _ = js_sys::eval(&format!("window.__TAURI__.core.invoke('mcp_remove', {payload})"));
}

#[cfg(target_arch = "wasm32")]
async fn ui_todo_list() -> Vec<String> {
    use wasm_bindgen::prelude::*;
    let Ok(p) = js_sys::eval("window.__TAURI__.core.invoke('todo_list', {})") else { return Vec::new() };
    let Ok(p) = p.dyn_into::<js_sys::Promise>() else { return Vec::new() };
    let Ok(v) = wasm_bindgen_futures::JsFuture::from(p).await else { return Vec::new() };
    let Ok(s) = js_sys::JSON::stringify(&v) else { return Vec::new() };
    serde_json::from_str::<Vec<String>>(&String::from(s)).unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
async fn ui_todo_add(content: &str, due_at: Option<i64>) -> Result<(), String> {
    use wasm_bindgen::prelude::*;
    let payload = serde_json::json!({ "content": content, "due_at": due_at });
    let promise = js_sys::eval(&format!("window.__TAURI__.core.invoke('todo_add', {payload})"))
        .map_err(js_error_text)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error_text)?;
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(js_error_text)
}

#[cfg(target_arch = "wasm32")]
async fn ui_todo_items() -> Vec<serde_json::Value> {
    use wasm_bindgen::prelude::*;
    let Ok(p) = js_sys::eval("window.__TAURI__.core.invoke('todo_items', {})") else { return Vec::new() };
    let Ok(p) = p.dyn_into::<js_sys::Promise>() else { return Vec::new() };
    let Ok(v) = wasm_bindgen_futures::JsFuture::from(p).await else { return Vec::new() };
    let Ok(s) = js_sys::JSON::stringify(&v) else { return Vec::new() };
    serde_json::from_str::<Vec<serde_json::Value>>(&String::from(s)).unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
async fn ui_todo_done(id: &str, done: bool) -> Result<(), String> {
    use wasm_bindgen::prelude::*;
    let payload = serde_json::json!({ "id": id, "done": done });
    let promise = js_sys::eval(&format!("window.__TAURI__.core.invoke('todo_done', {payload})"))
        .map_err(js_error_text)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error_text)?;
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(js_error_text)
}

#[cfg(target_arch = "wasm32")]
async fn ui_todo_remove(id: &str) -> Result<(), String> {
    use wasm_bindgen::prelude::*;
    let payload = serde_json::json!({ "id": id });
    let promise = js_sys::eval(&format!("window.__TAURI__.core.invoke('todo_remove', {payload})"))
        .map_err(js_error_text)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error_text)?;
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(js_error_text)
}

#[cfg(target_arch = "wasm32")]
async fn ui_todo_update(id: &str, content: &str, due_at: Option<i64>) -> Result<(), String> {
    use wasm_bindgen::prelude::*;
    let payload = serde_json::json!({ "id": id, "content": content, "due_at": due_at });
    let promise = js_sys::eval(&format!("window.__TAURI__.core.invoke('todo_update', {payload})"))
        .map_err(js_error_text)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error_text)?;
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(js_error_text)
}

#[cfg(target_arch = "wasm32")]
async fn ui_chat_model_set(path: &str) -> Result<String, String> {
    use wasm_bindgen::prelude::*;
    let payload = serde_json::json!({ "path": path });
    let promise = js_sys::eval(&format!("window.__TAURI__.core.invoke('chat_model_set', {payload})"))
        .map_err(js_error_text)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error_text)?;
    let value = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(js_error_text)?;
    Ok(value.as_string().unwrap_or_default())
}

#[cfg(target_arch = "wasm32")]
async fn ui_local_file_read(path: &str) -> Result<String, String> {
    use wasm_bindgen::prelude::*;
    let payload = serde_json::json!({ "path": path });
    let promise = js_sys::eval(&format!("window.__TAURI__.core.invoke('local_file_read', {payload})"))
        .map_err(js_error_text)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error_text)?;
    let value = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(js_error_text)?;
    value.as_string().ok_or_else(|| "读取结果格式错误".to_string())
}

#[cfg(target_arch = "wasm32")]
async fn ui_local_file_write(path: &str, content: &str) -> Result<String, String> {
    use wasm_bindgen::prelude::*;
    let payload = serde_json::json!({ "path": path, "content": content });
    let promise = js_sys::eval(&format!("window.__TAURI__.core.invoke('local_file_write', {payload})"))
        .map_err(js_error_text)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error_text)?;
    let value = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(js_error_text)?;
    Ok(value.as_string().unwrap_or_default())
}

#[cfg(target_arch = "wasm32")]
async fn ui_local_open_path(path: &str) -> Result<(), String> {
    use wasm_bindgen::prelude::*;
    let payload = serde_json::json!({ "path": path });
    let promise = js_sys::eval(&format!("window.__TAURI__.core.invoke('local_open_path', {payload})"))
        .map_err(js_error_text)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error_text)?;
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(js_error_text)
}

#[cfg(target_arch = "wasm32")]
fn ui_prefs_set(key: &str, value: &str) {
    let _ = js_sys::eval(&format!(
        "window.__TAURI__.core.invoke('prefs_set', {{ key: {}, value: {} }}).catch(function(e){{console.warn('prefs',e);}});",
        serde_json::to_string(key).unwrap_or_default(),
        serde_json::to_string(value).unwrap_or_default()
    ));
}

#[cfg(not(target_arch = "wasm32"))]
fn ui_prefs_set(_key: &str, _value: &str) {}

#[cfg(target_arch = "wasm32")]
async fn ui_prefs_get() -> Result<serde_json::Value, String> {
    use wasm_bindgen::prelude::*;
    let promise = js_sys::eval("window.__TAURI__.core.invoke('prefs_get', {})")
        .map_err(|e| format!("{e:?}"))?
        .dyn_into::<js_sys::Promise>()
        .map_err(|e| format!("{e:?}"))?;
    let value = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let text = js_sys::JSON::stringify(&value)
        .map_err(|e| format!("{e:?}"))?
        .as_string()
        .unwrap_or_default();
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

#[cfg(target_arch = "wasm32")]

async fn ui_load_session(id: &str) -> Result<Vec<Msg>, String> {
    parse_session_json(call_session("load", &[wasm_bindgen::JsValue::from_str(id)]).await?)
}

#[cfg(target_arch = "wasm32")]
async fn ui_load_preview(id: &str) -> Result<Vec<Msg>, String> {
    parse_session_json(call_session("preview", &[wasm_bindgen::JsValue::from_str(id)]).await?)
}

#[cfg(target_arch = "wasm32")]
async fn ui_save_session(id: &str, messages: &[Msg]) -> Result<SessionInfo, String> {
    let json = serde_json::to_string(messages).map_err(|e| e.to_string())?;
    parse_session_json(
        call_session(
            "save",
            &[wasm_bindgen::JsValue::from_str(id), wasm_bindgen::JsValue::from_str(&json)],
        )
        .await?,
    )
}

#[cfg(target_arch = "wasm32")]
async fn ui_delete_session(id: &str) -> Result<(), String> {
    call_session("remove", &[wasm_bindgen::JsValue::from_str(id)]).await?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
async fn ui_archive_session(id: &str) -> Result<(), String> {
    call_session("archive", &[wasm_bindgen::JsValue::from_str(id)]).await?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
async fn ui_clear_session(id: &str) -> Result<(), String> {
    call_session("clear", &[wasm_bindgen::JsValue::from_str(id)]).await?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]

fn store_active_session(id: &str) {
    let _ = js_sys::eval(&format!(
        "window.__zhimoSessionApi.setActive({})",
        serde_json::to_string(id).unwrap_or_default()
    ));
}

const TICK_JS: &str = "(function(){try{var A=window.AudioContext||window.webkitAudioContext;\
var c=window.__zA=window.__zA||new A();var t=c.currentTime;\
var o=c.createOscillator(),g=c.createGain();o.type='sine';o.frequency.value=660;\
g.gain.setValueAtTime(0.0001,t);g.gain.exponentialRampToValueAtTime(0.035,t+0.012);\
g.gain.exponentialRampToValueAtTime(0.0001,t+0.09);o.connect(g);g.connect(c.destination);\
o.start(t);o.stop(t+0.1);}catch(e){}})()";

const DING_JS: &str = "(function(){try{var A=window.AudioContext||window.webkitAudioContext;\
var c=window.__zA=window.__zA||new A();if(c.state==='suspended'){c.resume();}var t=c.currentTime;\
function n(f,st,d,g0){var o=c.createOscillator(),g=c.createGain();o.type='sine';o.frequency.value=f;\
g.gain.setValueAtTime(0.0001,t+st);g.gain.exponentialRampToValueAtTime(g0,t+st+0.012);\
g.gain.exponentialRampToValueAtTime(0.0001,t+st+d);o.connect(g);g.connect(c.destination);\
o.start(t+st);o.stop(t+st+d+0.02);}n(880,0,0.16,0.045);n(1318.5,0.085,0.22,0.035);}catch(e){}})()";

fn tauri_call(method: &str) {
    let js = format!("window.__TAURI__.window.getCurrentWindow().{method}()");
    let _ = js_sys::eval(&js);
}

fn play(js: &str) {
    let _ = js_sys::eval(js);
}

#[cfg(target_arch = "wasm32")]
fn in_tauri() -> bool {
    js_sys::eval("typeof window.__TAURI__ !== 'undefined'")
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

#[cfg(target_arch = "wasm32")]
fn later_ms(ms: i32, name: &str) {
    let _ = js_sys::eval(&format!(
        "setTimeout(function(){{ if(window.__zhimo_{name}) window.__zhimo_{name}(); }}, {ms})"
    ));
}

/// 每次发送递增；旧请求的回调据此丢弃，避免打断后旧回答落进新回合。
static REPLY_GENERATION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn bump_reply_generation() -> u32 {
    REPLY_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

fn reply_generation_is_current(gen: u32) -> bool {
    REPLY_GENERATION.load(std::sync::atomic::Ordering::Relaxed) == gen
}

/// 发送到 Tauri 后端；不在 Tauri 环境时返回 false（走本地占位回复）。
#[cfg(target_arch = "wasm32")]
fn invoke_send(
    text: String,
    model: String,
    mut messages: Signal<Vec<Msg>>,
    mut orb: Signal<String>,
    mut waiting: Signal<bool>,
) -> bool {
    use wasm_bindgen::prelude::*;
    if !in_tauri() {
        return false;
    }
    let hist = history_json(&messages());
    let _ = js_sys::eval("window.__zhimo_sentAt=Date.now()");
    let gen = bump_reply_generation();
    let token = format!("__zhimo_reply_{gen}");
    let slow = format!("__zhimo_reply2_{gen}");
    let cb = Closure::once(move |val: JsValue| {
        if !reply_generation_is_current(gen) {
            return;
        }
        if let Some(s) = val.as_string() {
            // 至少让“思考中”的状态停留 900ms，避免一闪而过
            let mut m2 = messages;
            let mut o2 = orb;
            let mut w2 = waiting;
            let cb2 = Closure::once(move || {
                if reply_generation_is_current(gen) {
                    on_reply(&mut m2, &mut o2, &mut w2, &s);
                }
            });
            let _ = js_sys::Reflect::set(
                &js_sys::global(),
                &JsValue::from_str(&slow),
                cb2.as_ref().unchecked_ref(),
            );
            cb2.forget();
            let slow_js = serde_json::to_string(&slow).unwrap_or_default();
            let _ = js_sys::eval(&format!(
                "(function(){{var d=Math.max(0,900-((Date.now()-(window.__zhimo_sentAt||0))));\
                 setTimeout(function(){{if(window[{slow_js}])window[{slow_js}]();}},d);}})()"
            ));
        }
    });
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &JsValue::from_str(&token),
        cb.as_ref().unchecked_ref(),
    );
    cb.forget();
    let esc = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    let token_js = serde_json::to_string(&token).unwrap_or_default();
    let js = format!(
        "window.__TAURI__.core.invoke('send_message', {{ text: \"{esc}\", model: \"{model}\", history: {hist}, sessionId: window.__zhimoSessionApi.getActive(), userKey: \"local-user\" }})\
         .then(function(r){{ if(window[{token_js}]) window[{token_js}](r); }})\
         .catch(function(){{ if(window[{token_js}]) window[{token_js}]('（连接不上后端）'); }});"
    );
    let _ = js_sys::eval(&js);
    true
}

/// 最近 8 轮对话（不含刚发出的这条），供大模型接续上下文。
#[cfg(target_arch = "wasm32")]
fn history_json(all: &[Msg]) -> String {
    let end = all.len();
    let start = end.saturating_sub(16);
    let mut turns: Vec<serde_json::Value> = all[start..end]
        .iter()
        .filter(|m| !m.text.trim().is_empty())
        .map(|m| {
            let content = m.text.replace("[bc]", "").replace("[/bc]", "");
            serde_json::json!({
                "role": if m.user { "user" } else { "assistant" },
                "content": content
            })
        })
        .collect();
    // The just-sent user message is passed separately as `text`; drop it here so
    // it isn't duplicated in history.
    if turns.last().and_then(|t| t.get("role")).and_then(|r| r.as_str()) == Some("user") {
        turns.pop();
    }
    serde_json::Value::Array(turns).to_string()
}

#[cfg(not(target_arch = "wasm32"))]
fn invoke_send(
    _text: String,
    _model: String,
    _messages: Signal<Vec<Msg>>,
    _orb: Signal<String>,
    _waiting: Signal<bool>,
) -> bool {
    false
}

fn on_reply(
    messages: &mut Signal<Vec<Msg>>,
    orb: &mut Signal<String>,
    waiting: &mut Signal<bool>,
    raw: &str,
) {
    waiting.set(false);
    // Replace the streaming placeholder with the finalized (corrected) reply.
    {
        let mut list = messages.write();
        if let Some(last) = list.last() {
            if !last.user {
                list.pop();
            }
        }
    }
    push_reply(messages, raw);
    orb.set("composing".into());
    play(DING_JS);
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::prelude::*;
        let mut orb2 = *orb;
        let cb = Closure::once(move || orb2.set("breathing".into()));
        let _ = js_sys::Reflect::set(
            &js_sys::global(),
            &JsValue::from_str("__zhimo_rest"),
            cb.as_ref().unchecked_ref(),
        );
        cb.forget();
        later_ms(2400, "rest");
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = orb;
    }
}

/// 解析 [bc] 与 <think> 标签后入列。
fn push_reply(messages: &mut Signal<Vec<Msg>>, raw: &str) {
    let mut text = raw.trim().to_string();
    let mut think: Option<String> = None;
    if let Some(i) = text.find("<think>") {
        if let Some(j) = text[i..].find("</think>") {
            let inner = text[i + "<think>".len()..i + j].trim().to_string();
            if !inner.is_empty() {
                think = Some(inner);
            }
            let tail = text[i + j + "</think>".len()..].trim().to_string();
            text = format!("{}{}", text[..i].trim(), tail).trim().to_string();
        }
    }
    text = text.replace("<|im_end|>", "");
    let (bc, inner) = if text.starts_with("[bc]") {
        let inner = text.trim_start_matches("[bc]");
        let inner = inner.strip_suffix("[/bc]").unwrap_or(inner);
        (true, inner.trim().to_string())
    } else {
        (false, text)
    };
    messages.push(Msg { text: inner, user: false, bc, think });
}

/// 订阅后端 info-row 事件，写入三行状态条（Tauri 环境才生效）。
#[cfg(target_arch = "wasm32")]
fn register_info_listener(mut ticker: Signal<Vec<TickerLine>>) {
    use wasm_bindgen::prelude::*;
    if !in_tauri() {
        return;
    }
    let cb = Closure::wrap(Box::new(move |payload: JsValue| {
        if let Some(s) = payload.as_string() {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                let text = v.get("text").and_then(|x| x.as_str()).unwrap_or("");
                if !text.is_empty() {
                    ticker.push(TickerLine { text: text.to_string() });
                    if ticker().len() > 40 {
                        ticker.write().remove(0);
                    }
                }
            }
        }
    }) as Box<dyn FnMut(JsValue)>);
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &JsValue::from_str("__zhimo_info"),
        cb.as_ref().unchecked_ref(),
    );
    cb.forget();
    let _ = js_sys::eval(
        "(function(){ try { window.__TAURI__.event.listen('info-row', function(e){ \
         if(window.__zhimo_info) window.__zhimo_info(JSON.stringify(e.payload)); }); } catch(e){} })()",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn register_info_listener(_ticker: Signal<Vec<TickerLine>>) {}

/// 流式输出：把后端 assistant-token 增量追加到最后一条助手消息。
#[cfg(target_arch = "wasm32")]
fn register_token_listener(mut messages: Signal<Vec<Msg>>, waiting: Signal<bool>) {
    use wasm_bindgen::prelude::*;
    if !in_tauri() {
        return;
    }
    let cb = Closure::wrap(Box::new(move |payload: JsValue| {
        if !waiting() {
            return;
        }
        if let Some(s) = payload.as_string() {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                let delta = v.get("delta").and_then(|x| x.as_str()).unwrap_or("");
                if delta.is_empty() {
                    return;
                }
                let mut list = messages.write();
                if let Some(last) = list.last_mut() {
                    if !last.user {
                        last.text.push_str(delta);
                    }
                }
            }
        }
    }) as Box<dyn FnMut(JsValue)>);
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &JsValue::from_str("__zhimo_token"),
        cb.as_ref().unchecked_ref(),
    );
    cb.forget();
    let _ = js_sys::eval(
        "(function(){ try { window.__TAURI__.event.listen('assistant-token', function(e){ \
         if(window.__zhimo_token) window.__zhimo_token(JSON.stringify(e.payload)); }); } catch(e){} })()",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn register_token_listener(_messages: Signal<Vec<Msg>>, _waiting: Signal<bool>) {}

/// P11: proactive utterances appear as assistant messages.
#[cfg(target_arch = "wasm32")]
fn register_proactive_listener(mut messages: Signal<Vec<Msg>>, waiting: Signal<bool>) {
    use wasm_bindgen::prelude::*;
    if !in_tauri() {
        return;
    }
    let cb = Closure::wrap(Box::new(move |payload: JsValue| {
        if waiting() {
            return;
        }
        if let Some(s) = payload.as_string() {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                let text = v.get("text").and_then(|x| x.as_str()).unwrap_or("");
                if !text.is_empty() {
                    push_reply(&mut messages, text);
                    play(DING_JS);
                }
            }
        }
    }) as Box<dyn FnMut(JsValue)>);
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &JsValue::from_str("__zhimo_proactive"),
        cb.as_ref().unchecked_ref(),
    );
    cb.forget();
    let _ = js_sys::eval(
        "(function(){ try { window.__TAURI__.event.listen('proactive', function(e){ \
         if(window.__zhimo_proactive) window.__zhimo_proactive(JSON.stringify(e.payload)); }); } catch(e){} })()",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn register_proactive_listener(_messages: Signal<Vec<Msg>>, _waiting: Signal<bool>) {}

/// Agent tool calls surface in the left ticker.
#[cfg(target_arch = "wasm32")]
fn register_agent_call_listener(mut ticker: Signal<Vec<TickerLine>>) {
    use wasm_bindgen::prelude::*;
    if !in_tauri() {
        return;
    }
    let cb = Closure::wrap(Box::new(move |payload: JsValue| {
        if let Some(s) = payload.as_string() {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                let tool = v.get("tool").and_then(|x| x.as_str()).unwrap_or("");
                let result = v.get("result").and_then(|x| x.as_str()).unwrap_or("");
                let short: String = result.chars().take(40).collect();
                ticker.push(TickerLine { text: format!("{tool} → {short}") });
                if ticker().len() > 40 {
                    ticker.write().remove(0);
                }
            }
        }
    }) as Box<dyn FnMut(JsValue)>);
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &JsValue::from_str("__zhimo_agentcall"),
        cb.as_ref().unchecked_ref(),
    );
    cb.forget();
    let _ = js_sys::eval(
        "(function(){ try { window.__TAURI__.event.listen('agent-call', function(e){ \
         if(window.__zhimo_agentcall) window.__zhimo_agentcall(JSON.stringify(e.payload)); }); } catch(e){} })()",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn register_agent_call_listener(_ticker: Signal<Vec<TickerLine>>) {}

#[cfg(target_arch = "wasm32")]
fn register_orb_listener() {
    use wasm_bindgen::prelude::*;
    if !in_tauri() {
        return;
    }
    let cb = Closure::wrap(Box::new(move |payload: JsValue| {
        let Some(raw) = js_sys::JSON::stringify(&payload).ok().and_then(|value| value.as_string()) else {
            return;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return;
        };
        let phase = value.get("phase").and_then(|v| v.as_str()).unwrap_or("breathing");
        let vitals = serde_json::json!({
            "valence": value.get("valence").and_then(|v| v.as_f64()).unwrap_or(0.05),
            "arousal": value.get("arousal").and_then(|v| v.as_f64()).unwrap_or(0.24),
            "focus": value.get("focus").and_then(|v| v.as_f64()).unwrap_or(0.42),
            "fatigue": value.get("fatigue").and_then(|v| v.as_f64()).unwrap_or(0.20),
            "afterglow": value.get("afterglow").and_then(|v| v.as_f64()).unwrap_or(0.0),
            "voice_active": value.get("voice_active").and_then(|v| v.as_bool()).unwrap_or(false),
            "voice_energy": value.get("voice_energy").and_then(|v| v.as_f64()).unwrap_or(0.0)
        });
        let phase = serde_json::to_string(phase).unwrap_or_else(|_| "\"breathing\"".into());
        let vitals = serde_json::to_string(&vitals).unwrap_or_else(|_| "{}".into());
        let _ = js_sys::eval(&format!(
            "window.__zhimoOrb&&window.__zhimoOrb.setState({phase});\
             window.__zhimoOrb&&window.__zhimoOrb.setLife({vitals});"
        ));
    }) as Box<dyn FnMut(JsValue)>);
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &JsValue::from_str("__zhimo_orb_event"),
        cb.as_ref().unchecked_ref(),
    );
    cb.forget();
    let _ = js_sys::eval(
        "(function(){try{window.__TAURI__.event.listen('orb-state',function(e){\
         if(window.__zhimo_orb_event)window.__zhimo_orb_event(e.payload);});}catch(_){}})()",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn register_orb_listener() {}

fn voice_ticker_line(message: String, error: Option<String>, active: bool) -> Option<TickerLine> {
    if let Some(err) = error {
        return Some(TickerLine { text: err });
    }
    if active && !message.is_empty() {
        return Some(TickerLine { text: message });
    }
    None
}


#[cfg(target_arch = "wasm32")]
fn invoke_voice(method: &str, args: &str) {
    // Surface failures instead of swallowing them: a silent reject here is exactly
    // what makes the voice button look "dead".
    let _ = js_sys::eval(&format!(
        "window.__TAURI__.core.invoke({:?}, {args}).catch(function(e){{\
           console.error('voice', {method:?}, e);\
           if(window.__zhimoVoiceError) window.__zhimoVoiceError(String(e && e.message ? e.message : e));\
         }});",
        method
    ));
}

#[cfg(not(target_arch = "wasm32"))]
fn invoke_voice(_method: &str, _args: &str) {}

fn js_error_text(error: wasm_bindgen::JsValue) -> String {
    error.as_string().unwrap_or_else(|| format!("{error:?}"))
}

#[cfg(target_arch = "wasm32")]
async fn ui_alarm_add(label: &str, at_ms: i64) -> Result<(), String> {
    use wasm_bindgen::prelude::*;
    let payload = serde_json::json!({ "label": label, "atMs": at_ms });
    let promise = js_sys::eval(&format!("window.__TAURI__.core.invoke('alarm_add', {payload})"))
        .map_err(js_error_text)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error_text)?;
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(js_error_text)
}

#[cfg(target_arch = "wasm32")]
async fn ui_alarm_remove(id: &str) -> Result<(), String> {
    use wasm_bindgen::prelude::*;
    let payload = serde_json::json!({ "id": id });
    let promise = js_sys::eval(&format!("window.__TAURI__.core.invoke('alarm_remove', {payload})"))
        .map_err(js_error_text)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error_text)?;
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(js_error_text)
}

#[cfg(target_arch = "wasm32")]
async fn ui_alarm_update(id: &str, label: &str, at_ms: i64) -> Result<(), String> {
    use wasm_bindgen::prelude::*;
    let payload = serde_json::json!({ "id": id, "label": label, "atMs": at_ms });
    let promise = js_sys::eval(&format!("window.__TAURI__.core.invoke('alarm_update', {payload})"))
        .map_err(js_error_text)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error_text)?;
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(js_error_text)
}

#[cfg(target_arch = "wasm32")]
fn datetime_local_value(ms: i64) -> String {
    js_sys::eval(&format!(
        "(function(){{var d=new Date({ms});var p=function(n){{return (n<10?'0':'')+n;}};\
         return d.getFullYear()+'-'+p(d.getMonth()+1)+'-'+p(d.getDate())+'T'+p(d.getHours())+':'+p(d.getMinutes());}})()"
    ))
    .ok()
    .and_then(|v| v.as_string())
    .unwrap_or_default()
}

#[cfg(not(target_arch = "wasm32"))]
fn datetime_local_value(_ms: i64) -> String {
    String::new()
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((month as i64 + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 0 = 周一，6 = 周日。
fn weekday_monday(year: i32, month: u32, day: u32) -> u32 {
    let days = days_from_civil(year, month, day);
    (((days + 3) % 7 + 7) % 7) as u32
}

fn parse_dt_value(value: &str) -> Option<(i32, u32, u32, u32, u32)> {
    let (date, time) = value.split_once('T')?;
    let mut date_parts = date.split('-');
    let year = date_parts.next()?.parse::<i32>().ok()?;
    let month = date_parts.next()?.parse::<u32>().ok()?;
    let day = date_parts.next()?.parse::<u32>().ok()?;
    let mut time_parts = time.split(':');
    let hour = time_parts.next()?.parse::<u32>().ok()?;
    let minute = time_parts.next()?.parse::<u32>().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some((year, month, day, hour.min(23), minute.min(59)))
}

fn dt_display(value: &str, placeholder: &str) -> String {
    match parse_dt_value(value) {
        Some((y, m, d, h, mi)) => format!("{y:04}年{m:02}月{d:02}日 {h:02}:{mi:02}"),
        None => placeholder.to_string(),
    }
}

#[cfg(target_arch = "wasm32")]
fn now_local_parts() -> (i32, u32, u32, u32, u32) {
    let date = js_sys::Date::new_0();
    (
        date.get_full_year() as i32,
        date.get_month() + 1,
        date.get_date(),
        date.get_hours(),
        date.get_minutes(),
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn now_local_parts() -> (i32, u32, u32, u32, u32) {
    (2026, 1, 1, 9, 0)
}

fn commit_datetime(
    mut value: Signal<String>,
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
) {
    value.set(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}"
    ));
}

fn format_size(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
    } else {
        format!("{:.0} MB", bytes as f64 / (1u64 << 20) as f64)
    }
}

#[component]
fn DateTimePicker(mut value: Signal<String>, placeholder: String) -> Element {
    let (now_year, now_month, now_day, _, _) = now_local_parts();
    let mut open = use_signal(|| false);
    let mut view_year = use_signal(move || now_year);
    let mut view_month = use_signal(move || now_month);
    let mut sel_day = use_signal(move || now_day);
    let mut hour = use_signal(|| 9u32);
    let mut minute = use_signal(|| 0u32);

    let first = weekday_monday(view_year(), view_month(), 1);
    let total = days_in_month(view_year(), view_month());
    let mut cells: Vec<Option<u32>> = Vec::with_capacity(42);
    for _ in 0..first {
        cells.push(None);
    }
    for day in 1..=total {
        cells.push(Some(day));
    }
    while cells.len() < 42 {
        cells.push(None);
    }

    rsx! {
        div { class: "dtp",
            button {
                class: "dtp-input",
                r#type: "button",
                onclick: move |_| {
                    let (y, m, d, h, mi) = parse_dt_value(&value()).unwrap_or_else(now_local_parts);
                    view_year.set(y);
                    view_month.set(m);
                    sel_day.set(d);
                    hour.set(h);
                    minute.set(mi);
                    open.set(!open());
                },
                "{dt_display(&value(), &placeholder)}"
            }
            if open() {
                div { class: "dtp-shield", onclick: move |_| open.set(false) }
                div { class: "dtp-pop",
                    div { class: "dtp-head",
                        button {
                            class: "dtp-nav",
                            r#type: "button",
                            onclick: move |_| {
                                let mut m = view_month();
                                let mut y = view_year();
                                if m == 1 { m = 12; y -= 1; } else { m -= 1; }
                                view_year.set(y);
                                view_month.set(m);
                            },
                            "‹"
                        }
                        span { class: "dtp-title", "{view_year()}年{view_month():02}月" }
                        button {
                            class: "dtp-nav",
                            r#type: "button",
                            onclick: move |_| {
                                let mut m = view_month();
                                let mut y = view_year();
                                if m == 12 { m = 1; y += 1; } else { m += 1; }
                                view_year.set(y);
                                view_month.set(m);
                            },
                            "›"
                        }
                    }
                    div { class: "dtp-grid",
                        for label in ["一", "二", "三", "四", "五", "六", "日"] {
                            span { class: "dtp-wd", "{label}" }
                        }
                        for cell in cells {
                            {
                                if let Some(day) = cell {
                                    rsx! {
                                        button {
                                            class: if sel_day() == day { "dtp-day sel" } else { "dtp-day" },
                                            r#type: "button",
                                            onclick: move |_| {
                                                sel_day.set(day);
                                                commit_datetime(value, view_year(), view_month(), sel_day(), hour(), minute());
                                            },
                                            "{day}"
                                        }
                                    }
                                } else {
                                    rsx! { span { class: "dtp-day muted" } }
                                }
                            }
                        }
                    }
                    div { class: "dtp-time",
                        div { class: "dtp-stepper",
                            button {
                                class: "dtp-step",
                                r#type: "button",
                                onclick: move |_| { hour.set((hour() + 23) % 24); commit_datetime(value, view_year(), view_month(), sel_day(), hour(), minute()); },
                                "−"
                            }
                            span { class: "dtp-clock", "{hour():02}" }
                            button {
                                class: "dtp-step",
                                r#type: "button",
                                onclick: move |_| { hour.set((hour() + 1) % 24); commit_datetime(value, view_year(), view_month(), sel_day(), hour(), minute()); },
                                "+"
                            }
                        }
                        span { class: "dtp-colon", ":" }
                        div { class: "dtp-stepper",
                            button {
                                class: "dtp-step",
                                r#type: "button",
                                onclick: move |_| { minute.set((minute() + 55) % 60); commit_datetime(value, view_year(), view_month(), sel_day(), hour(), minute()); },
                                "−"
                            }
                            span { class: "dtp-clock", "{minute():02}" }
                            button {
                                class: "dtp-step",
                                r#type: "button",
                                onclick: move |_| { minute.set((minute() + 5) % 60); commit_datetime(value, view_year(), view_month(), sel_day(), hour(), minute()); },
                                "+"
                            }
                        }
                    }
                    div { class: "dtp-actions",
                        button {
                            class: "cbtn",
                            r#type: "button",
                            onclick: move |_| {
                                let (y, m, d, h, mi) = now_local_parts();
                                view_year.set(y);
                                view_month.set(m);
                                sel_day.set(d);
                                hour.set(h);
                                minute.set(mi);
                                commit_datetime(value, view_year(), view_month(), sel_day(), hour(), minute());
                            },
                            "现在"
                        }
                        button {
                            class: "cbtn ok",
                            r#type: "button",
                            onclick: move |_| open.set(false),
                            "完成"
                        }
                    }
                }
            }
        }
    }
}

/// 把 `datetime-local` 的本地时间文本换算成毫秒时间戳。
#[cfg(target_arch = "wasm32")]
fn parse_datetime_ms(value: &str) -> Option<i64> {
    let quoted = serde_json::to_string(value).ok()?;
    js_sys::eval(&format!(
        "(function(){{var t=new Date({quoted}).getTime();return isNaN(t)?null:t;}})()"
    ))
    .ok()
    .and_then(|v| v.as_f64())
    .map(|v| v as i64)
}

#[cfg(target_arch = "wasm32")]
fn ui_startup_retry() {
    let _ = js_sys::eval(
        "window.__TAURI__.core.invoke('startup_retry', {}).catch(function(e){console.warn('startup_retry', e);});",
    );
}

#[cfg(target_arch = "wasm32")]
fn ui_app_exit() {
    let _ = js_sys::eval("window.__TAURI__.core.invoke('app_exit', {}).catch(function(){});");
}

#[cfg(target_arch = "wasm32")]
fn ui_open_logs_dir() {
    let _ = js_sys::eval(
        "window.__TAURI__.core.invoke('open_logs_dir', {}).catch(function(e){console.warn('logs', e);});",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn ui_open_logs_dir() {}

#[cfg(target_arch = "wasm32")]
fn ui_begin_startup() {
    let _ = js_sys::eval(
        "window.__TAURI__.core.invoke('begin_startup', {}).catch(function(){});",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn ui_begin_startup() {}

#[cfg(target_arch = "wasm32")]
fn register_startup_listeners(mut step: Signal<String>, mut failed: Signal<Option<String>>) {
    use wasm_bindgen::prelude::*;
    if !in_tauri() {
        return;
    }
    let progress_cb = Closure::wrap(Box::new(move |payload: JsValue| {
        let Some(raw) = js_sys::JSON::stringify(&payload).ok().and_then(|v| v.as_string()) else {
            return;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return;
        };
        let text = value
            .get("text")
            .and_then(|v| v.as_str())
            .or_else(|| value.get("step").and_then(|v| v.as_str()))
            .unwrap_or("");
        if !text.is_empty() {
            step.set(text.to_string());
        }
    }) as Box<dyn FnMut(JsValue)>);
    let error_cb = Closure::wrap(Box::new(move |payload: JsValue| {
        let message = js_sys::JSON::stringify(&payload)
            .ok()
            .and_then(|v| v.as_string())
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(String::from))
            .unwrap_or_else(|| "启动失败".to_string());
        failed.set(Some(message));
    }) as Box<dyn FnMut(JsValue)>);
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &JsValue::from_str("__zhimoStartupProgress"),
        progress_cb.as_ref().unchecked_ref(),
    );
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &JsValue::from_str("__zhimoStartupError"),
        error_cb.as_ref().unchecked_ref(),
    );
    progress_cb.forget();
    error_cb.forget();
    let _ = js_sys::eval(
        "(function(){try{window.__TAURI__.event.listen('startup-progress',function(e){\
         if(window.__zhimoStartupProgress)window.__zhimoStartupProgress(e.payload);});\
         window.__TAURI__.event.listen('startup-error',function(e){\
         if(window.__zhimoStartupError)window.__zhimoStartupError(e.payload);});}catch(_){}})()",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn register_startup_listeners(_step: Signal<String>, _failed: Signal<Option<String>>) {}

#[cfg(target_arch = "wasm32")]
fn mount_splash_orb() {
    let _ = js_sys::eval(
        "(function(){var n=0,t=setInterval(function(){\
         if(window.__zhimoOrb){clearInterval(t);\
         window.__zhimoOrb.mount('zhimo-splash-orb',48);\
         window.__zhimoOrb.setState('working');}\
         else if(++n>200){clearInterval(t);}},30);})()",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn mount_splash_orb() {}

#[cfg(target_arch = "wasm32")]
fn set_splash_orb_state(state: &str) {
    let _ = js_sys::eval(&format!(
        "window.__zhimoOrb && window.__zhimoOrb.setState('{state}')"
    ));
}

#[cfg(not(target_arch = "wasm32"))]
fn set_splash_orb_state(_state: &str) {}

/// splash 窗口视图：纯黑无边框小窗，思考球 + 启动进度。
#[component]
fn SplashApp() -> Element {
    let mut step = use_signal(|| "正在启动…".to_string());
    let mut failed = use_signal(|| None::<String>);
    use_effect(move || {
        register_startup_listeners(step, failed);
        ui_begin_startup();
        mount_splash_orb();
    });
    use_effect(move || {
        let text = step();
        let state = if text.contains("完成") {
            "afterglow"
        } else if text.contains("语音") {
            "composing"
        } else if text.contains("模型") {
            "solving"
        } else {
            "working"
        };
        set_splash_orb_state(state);
    });
    rsx! {
        document::Title { "知默" }
        document::Link { rel: "stylesheet", href: asset!("/assets/style.css") }
        document::Script { src: asset!("/assets/orb.js") }
        style { dangerous_inner_html: font_face_css() }
        div { class: "splash",
            div { class: "splash-top",
                div { class: "splash-orb-wrap",
                    canvas { id: "zhimo-splash-orb", class: "splash-orb" }
                }
                div { class: "splash-brand", "知默" }
            }
            div { class: "splash-bottom",
                div { class: "splash-status",
                    { failed().map(|message| rsx! {
                        div { class: "splash-error", "{message}" }
                        div { class: "splash-actions",
                            button {
                                class: "cbtn ok",
                                onclick: move |_| {
                                    failed.set(None);
                                    step.set("正在重试…".into());
                                    ui_startup_retry();
                                },
                                "重试"
                            }
                            button { class: "cbtn", onclick: move |_| ui_app_exit(), "退出" }
                        }
                    }) }
                    if failed().is_none() {
                        div { class: "splash-step", "{step}" }
                        div { class: "splash-track", div { class: "splash-sweep" } }
                    }
                }
                button {
                    class: "splash-log",
                    title: "打开加载日志目录",
                    aria_label: "打开加载日志目录",
                    onclick: move |_| ui_open_logs_dir(),
                    svg {
                        view_box: "0 0 16 16",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "1.2",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        path { d: "M4 2.5h5.5L12 5v8.5H4z" }
                        path { d: "M9.5 2.5V5H12" }
                        path { d: "M5.8 7.4h4.4M5.8 9.4h4.4M5.8 11.4h2.8" }
                    }
                }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn register_voice_error_listener(mut error: Signal<Option<String>>) {
    use wasm_bindgen::prelude::*;
    if !in_tauri() {
        return;
    }
    let cb = Closure::wrap(Box::new(move |value: JsValue| {
        if let Some(text) = value.as_string() {
            error.set(Some(text));
        }
    }) as Box<dyn FnMut(JsValue)>);
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &JsValue::from_str("__zhimoVoiceError"),
        cb.as_ref().unchecked_ref(),
    );
    cb.forget();
}

#[cfg(not(target_arch = "wasm32"))]
fn register_voice_error_listener(_error: Signal<Option<String>>) {}

#[cfg(target_arch = "wasm32")]
fn register_speaker_listener(mut message: Signal<String>) {
    use wasm_bindgen::prelude::*;
    if !in_tauri() {
        return;
    }
    let cb = Closure::wrap(Box::new(move |value: JsValue| {
        let Ok(text) = js_sys::JSON::stringify(&value).map(|v| v.as_string().unwrap_or_default()) else {
            return;
        };
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(name) = value.get("name").and_then(|v| v.as_str()) {
                message.set(format!("声纹：{name}"));
            }
        }
    }) as Box<dyn FnMut(JsValue)>);
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &JsValue::from_str("__zhimoSpeaker"),
        cb.as_ref().unchecked_ref(),
    );
    cb.forget();
    let _ = js_sys::eval(
        "(function(){try{window.__TAURI__.event.listen('speaker-match',function(e){\
         if(window.__zhimoSpeaker)window.__zhimoSpeaker(e.payload);});}catch(_){}})()",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn register_speaker_listener(_message: Signal<String>) {}

#[cfg(target_arch = "wasm32")]
fn register_voice_listener(
    mut active: Signal<bool>,
    mut phase: Signal<String>,
    mut message: Signal<String>,
    mut final_text: Signal<Option<String>>,
    mut level: Signal<f32>,
    mut wake_fired: Signal<bool>,
) {
    use wasm_bindgen::prelude::*;
    if !in_tauri() {
        return;
    }
    let state_cb = Closure::wrap(Box::new(move |payload: JsValue| {
        let Some(raw) = js_sys::JSON::stringify(&payload).ok().and_then(|v| v.as_string()) else { return };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else { return };
        active.set(value.get("active").and_then(|v| v.as_bool()).unwrap_or(false));
        phase.set(value.get("phase").and_then(|v| v.as_str()).unwrap_or("off").to_string());
        message.set(value.get("message").and_then(|v| v.as_str()).unwrap_or("").to_string());
    }) as Box<dyn FnMut(JsValue)>);
    let stt_cb = Closure::wrap(Box::new(move |payload: JsValue| {
        let Some(raw) = js_sys::JSON::stringify(&payload).ok().and_then(|v| v.as_string()) else { return };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else { return };
        if value.get("is_final").and_then(|v| v.as_bool()).unwrap_or(false) {
            if let Some(text) = value.get("text").and_then(|v| v.as_str()) {
                if !text.trim().is_empty() {
                    final_text.set(Some(text.trim().to_string()));
                }
            }
        }
    }) as Box<dyn FnMut(JsValue)>);
    let level_cb = Closure::wrap(Box::new(move |payload: JsValue| {
        let Some(raw) = js_sys::JSON::stringify(&payload).ok().and_then(|v| v.as_string()) else { return };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else { return };
        level.set(value.get("level").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32);
    }) as Box<dyn FnMut(JsValue)>);
    let wake_cb = Closure::wrap(Box::new(move |_payload: JsValue| {
        wake_fired.set(true);
    }) as Box<dyn FnMut(JsValue)>);
    let _ = js_sys::Reflect::set(&js_sys::global(), &JsValue::from_str("__zhimoVoiceState"), state_cb.as_ref().unchecked_ref());
    let _ = js_sys::Reflect::set(&js_sys::global(), &JsValue::from_str("__zhimoVoiceStt"), stt_cb.as_ref().unchecked_ref());
    let _ = js_sys::Reflect::set(&js_sys::global(), &JsValue::from_str("__zhimoVoiceLevel"), level_cb.as_ref().unchecked_ref());
    let _ = js_sys::Reflect::set(&js_sys::global(), &JsValue::from_str("__zhimoWake"), wake_cb.as_ref().unchecked_ref());
    state_cb.forget();
    stt_cb.forget();
    level_cb.forget();
    wake_cb.forget();
    let _ = js_sys::eval(
        "(function(){try{window.__TAURI__.event.listen('voice-state',function(e){if(window.__zhimoVoiceState)window.__zhimoVoiceState(e.payload);});\
         window.__TAURI__.event.listen('stt-result',function(e){if(window.__zhimoVoiceStt)window.__zhimoVoiceStt(e.payload);});\
         window.__TAURI__.event.listen('voice-level',function(e){if(window.__zhimoVoiceLevel)window.__zhimoVoiceLevel(e.payload);});\
         window.__TAURI__.event.listen('wake-word',function(e){if(window.__zhimoWake)window.__zhimoWake(e.payload);});}catch(_){}})()",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn register_voice_listener(
    _active: Signal<bool>,
    _phase: Signal<String>,
    _message: Signal<String>,
    _final_text: Signal<Option<String>>,
    _level: Signal<f32>,
    _wake_fired: Signal<bool>,
) {
}

/// 仅浏览器预览时轮播示例状态；桌面端只显示后端真实事件。
#[cfg(target_arch = "wasm32")]
fn start_ticker(mut ticker: Signal<Vec<TickerLine>>) {
    use wasm_bindgen::prelude::*;
    if in_tauri() {
        return;
    }
    let cb = Closure::wrap(Box::new(move |val: JsValue| {
        if let Some(s) = val.as_string() {
            ticker.push(TickerLine { text: s });
            if ticker().len() > 40 {
                ticker.write().remove(0);
            }
        }
    }) as Box<dyn FnMut(JsValue)>);
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &JsValue::from_str("__zhimo_tick"),
        cb.as_ref().unchecked_ref(),
    );
    cb.forget();
    let _ = js_sys::eval(
        "(function(){var L=[\
          '记住了：十点吃药',\
          '这条由 zhimo-tiny 回答',\
          '复杂问题会调用你的在线模型',\
          '已经静音，不会主动打扰你',\
          '找到 3 条相关记录',\
          '夜里回复会短一点',\
          '今天聊了 6 句',\
          '记录只存在这台电脑上'];\
          var i=0;setInterval(function(){if(window.__zhimo_tick){window.__zhimo_tick(L[i%L.length]);i++;}},4500);})()",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn start_ticker(_ticker: Signal<Vec<TickerLine>>) {}

#[component]
fn App() -> Element {
    let mut draft = use_signal(String::new);
    let mut orb = use_signal(|| "breathing".to_string());
    let mut waiting = use_signal(|| false);
    let mut loading = use_signal(|| true);
    let mut ready = use_signal(|| false);
    let mut booting = use_signal(|| true);
    let mut sessions = use_signal(Vec::<SessionInfo>::new);
    let mut active_id = use_signal(String::new);
    let mut messages = use_signal(Vec::<Msg>::new);
    let mut theme_light = use_signal(|| false);
    let mut lang = use_signal(|| Lang::Zh);
    let voice_active = use_signal(|| false);
    let mut voice_phase = use_signal(|| "off".to_string());
    let voice_message = use_signal(String::new);
    let voice_level = use_signal(|| 0.0f32);
    let mut voice_final = use_signal(|| None::<String>);
    let mut wake_fired = use_signal(|| false);
    let mut voice_error = use_signal(|| None::<String>);
    let ticker = use_signal(|| {
        vec![
            TickerLine { text: "在线顾问可在「工作台」配置".into() },
            TickerLine { text: "记录只存在这台电脑上".into() },
            TickerLine { text: "有事直接说".into() },
        ]
    });
    let model = use_signal(load_model);
    use_effect(move || {
        let _ = js_sys::eval(
            "(function(){if(document.getElementById('zhimo-no-scrollbars'))return;\
             var s=document.createElement('style');s.id='zhimo-no-scrollbars';\
             s.textContent='.thread,.session-list{scrollbar-width:none!important;}\
             .thread::-webkit-scrollbar,.session-list::-webkit-scrollbar{display:none!important;width:0!important;height:0!important;}';\
             document.head.appendChild(s);})()",
        );
        register_info_listener(ticker);
        register_token_listener(messages, waiting);
        register_proactive_listener(messages, waiting);
        register_agent_call_listener(ticker);
        register_orb_listener();
        register_voice_listener(voice_active, voice_phase, voice_message, voice_final, voice_level, wake_fired);
        register_speaker_listener(voice_message);
        register_voice_error_listener(voice_error);
        start_ticker(ticker);
    });
    use_effect(move || {
        if !booting() {
            return;
        }
        booting.set(false);
        spawn_local(async move {
            wait_session_api().await;
            if !in_tauri() {
                // 浏览器预览：侧栏也读取 localStorage 会话，便于检查交互。
                if let Ok(list) = ui_list_sessions().await {
                    let stored = js_sys::eval("window.__zhimoSessionApi.getActive()")
                        .ok()
                        .and_then(|v| v.as_string())
                        .unwrap_or_default();
                    let active = if list.iter().any(|s| s.id == stored) {
                        stored
                    } else {
                        list.first().map(|s| s.id.clone()).unwrap_or_default()
                    };
                    sessions.set(list);
                    if !active.is_empty() {
                        if let Ok(msgs) = ui_load_session(&active).await {
                            active_id.set(active.clone());
                            store_active_session(&active);
                            messages.set(msgs);
                        }
                    }
                }
                loading.set(false);
                ready.set(true);
                return;
            }
            let greeting = home_greeting();
            if let Ok(home) = ui_ensure_home_session(&greeting).await {
                let _ = ui_list_sessions().await.map(|list| sessions.set(list));
                if let Ok(msgs) = ui_load_session("home").await {
                    active_id.set("home".into());
                    store_active_session("home");
                    messages.set(msgs);
                }
            } else if let Ok(s) = ui_create_session().await {
                active_id.set(s.id.clone());
                store_active_session(&s.id);
                sessions.set(vec![s]);
                messages.set(Vec::new());
            }
            loading.set(false);
            ready.set(true);
        });
    });
    use_effect(move || {
        if wake_fired() {
            wake_fired.set(false);
            voice_phase.set("loading".to_string());
        }
    });
    use_effect(move || {
        spawn_local(async move {
            if let Ok(prefs) = ui_prefs_get().await {
                theme_light.set(prefs.get("ui.theme").and_then(|v| v.as_str()) == Some("light"));
                lang.set(Lang::from_code(
                    prefs.get("ui.lang").and_then(|v| v.as_str()).unwrap_or("zh"),
                ));
            }
        });
    });
    use_effect(move || {
        if let Some(text) = voice_final() {
            voice_final.set(None);
            draft.set(text);
            do_send(messages, draft, orb, waiting, loading, model);
        }
    });
    use_effect(move || {
        let snapshot = messages();
        let id = active_id();
        if !(ready() && !loading() && !id.is_empty()) {
            return;
        }
        // 防抖：600ms 内没有新变化才落库，避免流式 token 逐条触发写盘。
        spawn_local(async move {
            wait_ms(600).await;
            if active_id() != id || messages() != snapshot {
                return;
            }
            if let Ok(info) = ui_save_session(&id, &snapshot).await {
                // 只更新仍然存在的会话；已被删除的会话不能被延迟保存写回列表。
                if let Some(current) = sessions.write().iter_mut().find(|s| s.id == info.id) {
                    *current = info;
                }
            }
        });
    });

    rsx! {
        document::Title { "知默" }
        document::Link { rel: "stylesheet", href: asset!("/assets/style.css") }
        document::Link { rel: "stylesheet", href: asset!("/assets/voice.css") }
        document::Link { rel: "icon", r#type: "image/svg+xml", href: asset!("/assets/favicon.svg") }
        document::Script { src: asset!("/assets/orb.js") }
        document::Script { src: asset!("/assets/sessions.js") }
        style { dangerous_inner_html: font_face_css() }
        div {
            class: if loading() {
                if theme_light() { "app theme-light switching" } else { "app theme-dark switching" }
            } else if theme_light() {
                "app theme-light"
            } else {
                "app theme-dark"
            },
            TitleBar { lang: lang() }
            main {
                class: "main",
                section { class: "col",
                    Orb { state: orb }
                    StatusTicker { ticker, extra: voice_ticker_line(voice_message(), voice_error(), voice_active()) }
                }
                section { class: "col",
                    Dialogue { messages, waiting, draft, orb, model, loading, voice_active, voice_phase, voice_message, voice_level, lang: lang() }
                    Composer { messages, draft, orb, waiting, loading, model, voice_active, active_id, voice_phase, lang: lang() }
                }
                section { class: "col session-col",
                    SessionRail {
                        sessions,
                        active_id,
                        messages,
                        waiting,
                        loading,
                        theme_light,
                        lang: lang(),
                        on_lang: move |next: Lang| {
                            lang.set(next);
                            ui_prefs_set("ui.lang", next.code());
                        },
                    }
                }
            }
        }
    }
}

fn scroll_session_bottom() {
    let _ = js_sys::eval(
        "requestAnimationFrame(function(){var el=document.getElementById('session-list');\
         if(el)el.scrollTo({top:el.scrollHeight,behavior:'smooth'});})",
    );
}

fn scroll_session_into_view(id: &str) {
    let quoted = serde_json::to_string(id).unwrap_or_default();
    let _ = js_sys::eval(&format!(
        "requestAnimationFrame(function(){{var el=document.querySelector('.session-row[data-session-id='+{quoted}+']');\
         if(el)el.scrollIntoView({{block:'nearest',behavior:'smooth'}});}})"
    ));
}

fn set_dialogue_animation(name: &str) {
    let quoted = serde_json::to_string(name).unwrap_or_default();
    let _ = js_sys::eval(&format!(
        "(function(){{var el=document.getElementById('zhimo-dialogue');if(!el)return;\
         el.classList.remove('slide-out-down','slide-out-up','slide-in-up','slide-in-down');\
         if({quoted})el.classList.add({quoted});}})()"
    ));
}

#[cfg(target_arch = "wasm32")]
fn format_session_time(timestamp: i64) -> String {
    js_sys::eval(&format!(
        "new Date({timestamp}).toLocaleString('zh-CN',{{month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit',hour12:false}})"
    ))
    .ok()
    .and_then(|value| value.as_string())
    .unwrap_or_default()
}

#[cfg(not(target_arch = "wasm32"))]
fn format_session_time(_timestamp: i64) -> String {
    String::new()
}

#[cfg(target_arch = "wasm32")]
async fn wait_ms(ms: i32) {
    if let Ok(value) = js_sys::eval(&format!("new Promise(function(r){{setTimeout(r,{ms});}})")) {
        if let Ok(promise) = value.dyn_into::<js_sys::Promise>() {
            let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn start_new_session(
    mut sessions: Signal<Vec<SessionInfo>>,
    mut active_id: Signal<String>,
    mut messages: Signal<Vec<Msg>>,
    waiting: Signal<bool>,
    mut loading: Signal<bool>,
) {
    if waiting() || loading() {
        return;
    }
    let old_id = active_id();
    let old_messages = messages();
    // 已经在一个空的新对话里，再点“新建”就复用它，避免堆积空会话。
    if !old_id.is_empty() && old_id != "home" && old_messages.is_empty() {
        return;
    }
    loading.set(true);
    invoke_voice("voice_switch", "{\"sessionId\":\"\"}");
    wasm_bindgen_futures::spawn_local(async move {
        if !old_id.is_empty() {
            let _ = ui_save_session(&old_id, &old_messages).await;
        }
        if let Ok(s) = ui_create_session().await {
            active_id.set(s.id.clone());
            store_active_session(&s.id);
            messages.set(Vec::new());
            sessions.write().push(s);
            scroll_session_bottom();
        }
        loading.set(false);
    });
}

#[cfg(target_arch = "wasm32")]
fn start_switch_session(
    id: String,
    mut sessions: Signal<Vec<SessionInfo>>,
    mut active_id: Signal<String>,
    mut messages: Signal<Vec<Msg>>,
    waiting: Signal<bool>,
    mut loading: Signal<bool>,
) {
    if waiting() || loading() || id == active_id() {
        return;
    }
    let old_id = active_id();
    let old_messages = messages();
    let list = sessions();
    let old_has_messages = list.iter().find(|s| s.id == old_id).map(|s| s.has_messages).unwrap_or(false);
    let old_index = list.iter().position(|s| s.id == old_id);
    let new_index = list.iter().position(|s| s.id == id);
    let moving_down = match (old_index, new_index) {
        (Some(old), Some(new)) => new > old,
        _ => true,
    };
    loading.set(true);
    invoke_voice(
        "voice_switch",
        &serde_json::json!({ "sessionId": id.clone() }).to_string(),
    );
    wasm_bindgen_futures::spawn_local(async move {
        if !old_id.is_empty() {
            let _ = ui_save_session(&old_id, &old_messages).await;
        }
        // 只有内存和数据库都确认没有消息时，才清理离开的空会话；
        // 避免消息尚未加载时误删真实对话。
        if !old_id.is_empty()
            && old_id != "home"
            && old_messages.is_empty()
            && !old_has_messages
        {
            let _ = ui_delete_session(&old_id).await;
            sessions.write().retain(|s| s.id != old_id);
        }
        set_dialogue_animation(if moving_down { "slide-out-up" } else { "slide-out-down" });
        wait_ms(130).await;
        if let Ok(msgs) = ui_load_session(&id).await {
            active_id.set(id.clone());
            store_active_session(&id);
            messages.set(msgs);
            wait_ms(24).await;
            set_dialogue_animation(if moving_down { "slide-in-down" } else { "slide-in-up" });
            scroll_session_into_view(&id);
            wait_ms(190).await;
            set_dialogue_animation("");
        } else {
            set_dialogue_animation("");
        }
        loading.set(false);
    });
}

#[cfg(target_arch = "wasm32")]
fn start_remove_session(
    id: String,
    archive: bool,
    mut sessions: Signal<Vec<SessionInfo>>,
    mut active_id: Signal<String>,
    mut messages: Signal<Vec<Msg>>,
    waiting: Signal<bool>,
) {
    // 只有“正在生成中的当前会话”暂缓删除；其余删除立即执行，不被切换动画的 loading 丢弃。
    if waiting() && active_id() == id {
        return;
    }
    wasm_bindgen_futures::spawn_local(async move {
        let was_active = active_id() == id;
        if archive {
            let _ = ui_archive_session(&id).await;
        } else {
            let _ = ui_delete_session(&id).await;
        }
        // 以数据库为准刷新侧栏，避免本地 retain 与写盘/延迟保存产生竞态。
        match ui_list_sessions().await {
            Ok(list) => sessions.set(list),
            Err(_) => {
                sessions.write().retain(|s| s.id != id);
            }
        }
        if was_active {
            if let Ok(s) = ui_create_session().await {
                active_id.set(s.id.clone());
                store_active_session(&s.id);
                messages.set(Vec::new());
                match ui_list_sessions().await {
                    Ok(list) => sessions.set(list),
                    Err(_) => sessions.write().push(s),
                }
                scroll_session_bottom();
            }
        }
    });
}

#[cfg(target_arch = "wasm32")]
fn start_clear_home(
    mut sessions: Signal<Vec<SessionInfo>>,
    mut messages: Signal<Vec<Msg>>,
    mut loading: Signal<bool>,
) {
    if loading() {
        return;
    }
    loading.set(true);
    wasm_bindgen_futures::spawn_local(async move {
        let _ = ui_clear_session("home").await;
        messages.set(Vec::new());
        if let Ok(list) = ui_list_sessions().await {
            sessions.set(list);
        }
        loading.set(false);
    });
}

#[cfg(target_arch = "wasm32")]
fn start_preview_load(
    id: String,
    mut hovered: Signal<Option<String>>,
    mut preview: Signal<Vec<Msg>>,
) {
    hovered.set(Some(id.clone()));
    preview.set(Vec::new());
    wasm_bindgen_futures::spawn_local(async move {
        // 鼠标扫过整列时不要每个会话都发一次 IPC。
        wait_ms(120).await;
        if hovered().as_deref() != Some(id.as_str()) {
            return;
        }
        if let Ok(msgs) = ui_load_preview(&id).await {
            if hovered().as_deref() == Some(id.as_str()) {
                preview.set(msgs);
            }
        }
    });
}

#[cfg(target_arch = "wasm32")]
fn bind_session_preview_events(
    mut hovered: Signal<Option<String>>,
    mut preview: Signal<Vec<Msg>>,
) {
    use wasm_bindgen::prelude::*;
    let enter = Closure::wrap(Box::new(move |value: JsValue| {
        let id = value.as_string().unwrap_or_default();
        if !id.is_empty() && hovered().as_deref() != Some(id.as_str()) {
            start_preview_load(id, hovered, preview);
        }
    }) as Box<dyn FnMut(JsValue)>);
    let leave = Closure::wrap(Box::new(move |value: JsValue| {
        let id = value.as_string().unwrap_or_default();
        if hovered().as_deref() == Some(id.as_str()) {
            hovered.set(None);
        }
    }) as Box<dyn FnMut(JsValue)>);
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &JsValue::from_str("__zhimoSessionEnter"),
        enter.as_ref().unchecked_ref(),
    );
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &JsValue::from_str("__zhimoSessionLeave"),
        leave.as_ref().unchecked_ref(),
    );
    enter.forget();
    leave.forget();
    let _ = js_sys::eval(
        "(function(){var list=document.getElementById('session-list');if(!list||list.__zhimoBound)return;\
         list.__zhimoBound=true;function rowOf(t){return t&&t.closest?t.closest('.session-row'):null;}\
         function enter(r){if(!r)return;\
         if(window.__zhimoSessionEnter)window.__zhimoSessionEnter(r.dataset.sessionId);}\
         list.addEventListener('mouseover',function(e){enter(rowOf(e.target));});\
         list.addEventListener('mouseout',function(e){var r=rowOf(e.target);if(!r)return;\
         if(!r.contains(e.relatedTarget)&&window.__zhimoSessionLeave)window.__zhimoSessionLeave(r.dataset.sessionId);});\
         list.addEventListener('focusin',function(e){enter(rowOf(e.target));});\
         list.addEventListener('focusout',function(e){var r=rowOf(e.target);if(!r)return;\
         if(!r.contains(e.relatedTarget)&&window.__zhimoSessionLeave)window.__zhimoSessionLeave(r.dataset.sessionId);});})()",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn bind_session_preview_events(
    _hovered: Signal<Option<String>>,
    _preview: Signal<Vec<Msg>>,
) {
}

#[component]
fn SessionRail(
    sessions: Signal<Vec<SessionInfo>>,
    active_id: Signal<String>,
    messages: Signal<Vec<Msg>>,
    waiting: Signal<bool>,
    loading: Signal<bool>,
    mut theme_light: Signal<bool>,
    lang: Lang,
    on_lang: EventHandler<Lang>,
) -> Element {
    let mut hovered = use_signal(|| None::<String>);
    let mut home_hover = use_signal(|| false);
    let mut preview = use_signal(Vec::<Msg>::new);
    let mut confirm = use_signal(|| None::<(String, bool)>);
    let mut clear_confirm = use_signal(|| false);
    let mut settings_open = use_signal(|| false);
    let mut wake_on = use_signal(|| false);
    let mut wake_word = use_signal(|| "知默".to_string());
    let mut speaker_msg = use_signal(String::new);
    let mut enroll_name = use_signal(|| "我".to_string());
    let mut speaker_profiles = use_signal(Vec::<serde_json::Value>::new);
    let mut speaker_on = use_signal(|| false);
    let mut speaker_busy = use_signal(|| false);
    let mut alarm_label = use_signal(String::new);
    let mut alarm_at = use_signal(String::new);
    let mut alarm_edit_id = use_signal(String::new);
    let mut alarms = use_signal(Vec::<serde_json::Value>::new);
    let mut api_on = use_signal(|| true);
    let mut api_base = use_signal(|| "https://open.bigmodel.cn/api/paas/v4".to_string());
    let mut api_key = use_signal(String::new);
    let mut api_model = use_signal(|| "glm-4.7-flash".to_string());

    let mut todo_input = use_signal(String::new);
    let mut todo_due = use_signal(String::new);
    let mut todo_rows = use_signal(Vec::<serde_json::Value>::new);
    let mut todo_edit_id = use_signal(String::new);
    let mut todo_edit_content = use_signal(String::new);
    let mut todo_edit_due = use_signal(String::new);
    let mut local_roots = use_signal(String::new);
    let mut local_path = use_signal(String::new);
    let mut local_content = use_signal(String::new);
    let mut local_msg = use_signal(String::new);
    let mut local_confirm = use_signal(|| None::<(String, String, String)>);
    let mut chat_models = use_signal(Vec::<serde_json::Value>::new);
    let mut chat_model_path = use_signal(String::new);
    let mut chat_model_input = use_signal(String::new);
    let mut chat_model_msg = use_signal(String::new);
    let mut tts_speed = use_signal(|| "1.15".to_string());
    let mut weather_on = use_signal(|| false);
    let mut search_on = use_signal(|| false);
    let mut agent_on = use_signal(|| true);
    let mut net_online = use_signal(|| false);
    let mut skills = use_signal(Vec::<serde_json::Value>::new);
    let mut mcp_servers = use_signal(Vec::<serde_json::Value>::new);
    let mut mcp_name = use_signal(String::new);
    let mut mcp_cmd = use_signal(String::new);
    let mut mcp_args = use_signal(String::new);
    let mut agent_panel_open = use_signal(|| false);
    let preview_msgs = preview();
    let theme_label = if theme_light() { tr(lang, "light") } else { tr(lang, "dark") };
    let net_label = if net_online() { tr(lang, "online") } else { tr(lang, "offline") };
    let alarm_submit_label = if alarm_edit_id().is_empty() {
        tr(lang, "add_alarm")
    } else {
        tr(lang, "save_changes")
    };

    use_effect(move || {
        bind_session_preview_events(hovered, preview);
    });

    let all_sessions = sessions();
    let home_session = all_sessions.iter().find(|s| s.id == "home").cloned();
    let normal_sessions = all_sessions
        .iter()
        .filter(|s| s.id != "home")
        .cloned()
        .collect::<Vec<_>>();
    let hover_index = hovered().as_ref().and_then(|id| normal_sessions.iter().position(|s| &s.id == id));

    rsx! {
        aside { class: "session-rail",
            div { id: "session-list", class: "session-list",
                if home_session.is_some() {
                    div {
                        class: if active_id() == "home" { "session-home on" } else { "session-home" },
                        role: "button",
                        tabindex: "0",
                        aria_label: "主页",
                        onclick: move |_| start_switch_session("home".into(), sessions, active_id, messages, waiting, loading),
                        onmouseenter: move |_| home_hover.set(true),
                        onmouseleave: move |_| home_hover.set(false),
                        div { class: "session-home-tick" }
                        if home_hover() {
                            div {
                                class: "session-home-actions",
                                button {
                                    class: "session-action danger",
                                    title: tr(lang, "clear_home"),
                                    aria_label: tr(lang, "clear_home"),
                                    onclick: move |e| {
                                        e.stop_propagation();
                                        clear_confirm.set(true);
                                    },
                                    svg {
                                        view_box: "0 0 16 16",
                                        fill: "none",
                                        stroke: "currentColor",
                                        stroke_width: "1.3",
                                        stroke_linecap: "round",
                                        stroke_linejoin: "round",
                                        path { d: "M4.5 5.5h7M6 5.5V3.8h4v1.7M5.2 5.5l.6 7h4.4l.6-7M7 8v3M9 8v3" }
                                    }
                                }
                            }
                        }
                    }
                }
                for (idx, s) in normal_sessions.iter().enumerate() {
                    {
                        let id = s.id.clone();
                        let key_id = id.clone();
                        let title = s.title.clone();
                        let on = active_id() == s.id;
                        let is_hover = hovered().as_deref() == Some(s.id.as_str());
                        let neighbor = hover_index.map(|h| h.abs_diff(idx) == 1).unwrap_or(false);
                        let row_class = if on && is_hover {
                            "session-row on hover"
                        } else if on {
                            "session-row on"
                        } else if is_hover {
                            "session-row hover"
                        } else if neighbor {
                            "session-row neighbor"
                        } else {
                            "session-row"
                        };
                        let pop_time = if is_hover { format_session_time(s.updated_at) } else { String::new() };
                        let pop_id = id.clone();
                        let delete_id = pop_id.clone();
                        rsx! {
                            div {
                                key: "{s.id}",
                                "data-session-id": "{s.id}",
                                class: "{row_class}",
                                role: "button",
                                tabindex: "0",
                                onclick: move |_| start_switch_session(
                                    id.clone(), sessions, active_id, messages, waiting, loading
                                ),
                                onkeydown: move |e| {
                                    if e.key() == Key::Enter {
                                        start_switch_session(key_id.clone(), sessions, active_id, messages, waiting, loading);
                                    }
                                },
                                aria_label: "{title}",
                                div { class: "session-tick" }
                                div {
                                    class: "session-row-actions",
                                    onclick: move |e| e.stop_propagation(),
                                    button {
                                        class: "session-action",
                                        title: tr(lang, "archive"),
                                        aria_label: tr(lang, "archive"),
                                        tabindex: if is_hover { 0 } else { -1 },
                                        onclick: move |e| {
                                            e.stop_propagation();
                                            confirm.set(Some((pop_id.clone(), true)));
                                        },
                                        svg {
                                            view_box: "0 0 16 16",
                                            fill: "none",
                                            stroke: "currentColor",
                                            stroke_width: "1.3",
                                            stroke_linecap: "round",
                                            stroke_linejoin: "round",
                                            path { d: "M3 6.5h10v7H3z" }
                                            path { d: "M8 3v6M5.8 7.2 8 9.4l2.2-2.2" }
                                        }
                                    }
                                    button {
                                        class: "session-action danger",
                                        title: tr(lang, "delete"),
                                        aria_label: tr(lang, "delete"),
                                        tabindex: if is_hover { 0 } else { -1 },
                                        onclick: move |e| {
                                            e.stop_propagation();
                                            confirm.set(Some((delete_id.clone(), false)));
                                        },
                                        svg {
                                            view_box: "0 0 16 16",
                                            fill: "none",
                                            stroke: "currentColor",
                                            stroke_width: "1.3",
                                            stroke_linecap: "round",
                                            stroke_linejoin: "round",
                                            path { d: "M4.5 5.5h7M6 5.5V3.8h4v1.7M5.2 5.5l.6 7h4.4l.6-7M7 8v3M9 8v3" }
                                        }
                                    }
                                }
                                if is_hover {
                                    div {
                                        id: "session-preview",
                                        class: "session-popover",
                                        onclick: move |e| e.stop_propagation(),
                                        div { class: "session-popover-time", "最后聊天 · {pop_time}" }
                                        div { class: "session-preview-list",
                                            for m in preview_msgs.iter().rev().take(3).rev() {
                                                div { class: if m.user { "session-preview user" } else { "session-preview" },
                                                    span { class: "session-preview-role", if m.user { "你" } else { "知默" } }
                                                    span { class: "session-preview-text", "{m.text}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "session-footer",
                div { class: "session-footer-row",
                button {
                    class: "session-tool",
                    title: tr(lang, "workbench"),
                    aria_label: tr(lang, "workbench"),
                    onclick: move |_| {
                        settings_open.set(true);

                        let mut wake = wake_on;
                        let mut word = wake_word;
                        let mut a_on = api_on;
                        let mut a_base = api_base;
                        let mut a_key = api_key;
                        let mut a_model = api_model;

                        let mut w_on = weather_on;
                        let mut s_on = search_on;
                        let mut t_list = todo_rows;
                        let mut ag_on = agent_on;
                        let mut n_on = net_online;
                        let mut sk = skills;
                        let mut mc = mcp_servers;
                        let mut al = alarms;
                        let mut sp = speaker_profiles;
                        let mut sp_on = speaker_on;
                        let mut roots = local_roots;
                        let mut cm = chat_models;
                        spawn_local(async move {
                            if let Ok(value) = ui_prefs_get().await {
                                wake.set(
                                    value.get("wake.enabled").and_then(|v| v.as_str()) == Some("1"),
                                );
                                if let Some(label) = value.get("wake.word").and_then(|v| v.as_str()) {
                                    word.set(label.to_string());
                                }
                                a_on.set(value.get("api.enabled").and_then(|v| v.as_str()).map(|s| s == "1").unwrap_or(true));
                                if let Some(v) = value.get("api.base_url").and_then(|v| v.as_str()) { a_base.set(v.to_string()); }
                                if let Some(v) = value.get("api.key").and_then(|v| v.as_str()) { a_key.set(v.to_string()); }
                                if let Some(v) = value.get("api.model").and_then(|v| v.as_str()) { a_model.set(v.to_string()); }
                                w_on.set(value.get("tools.weather").and_then(|v| v.as_str()) == Some("1"));
                                s_on.set(value.get("tools.search").and_then(|v| v.as_str()) == Some("1"));
                                if let Some(v) = value.get("tools.fs_roots").and_then(|v| v.as_str()) {
                                    roots.set(v.to_string());
                                }
                                if let Some(v) = value.get("chat.model_path").and_then(|v| v.as_str()) {
                                    chat_model_path.set(v.to_string());
                                    chat_model_input.set(v.to_string());
                                }
                                if let Some(v) = value.get("tts.speed").and_then(|v| v.as_str()) {
                                    tts_speed.set(v.to_string());
                                }
                            }
                            t_list.set(ui_todo_items().await);
                            al.set(ui_json_list("alarm_list").await);
                            sp.set(ui_json_list("speaker_list").await);
                            let status = ui_speaker_status().await;
                            sp_on.set(status.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false));
                            let (en, on) = ui_agent_status().await;
                            ag_on.set(en);
                            n_on.set(on);
                            sk.set(ui_json_list("skills_list").await);
                            mc.set(ui_json_list("mcp_list").await);
                            cm.set(ui_json_list("chat_model_list").await);
                        });
                    },
                    svg {
                        view_box: "0 0 16 16",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "1.35",
                        stroke_linecap: "round",
                        path { d: "M8 6.2a1.8 1.8 0 1 0 0 3.6 1.8 1.8 0 0 0 0-3.6Z" }
                        path { d: "M8 2.2v1.3M8 12.5v1.3M2.2 8h1.3M12.5 8h1.3M3.9 3.9l.9.9M11.2 11.2l.9.9M12.1 3.9l-.9.9M4.8 11.2l-.9.9" }
                    }
                }
                div { class: "session-footer-gap" }
                button {
                    class: "session-new",
                    title: tr(lang, "new_chat"),
                    onclick: move |_| start_new_session(sessions, active_id, messages, waiting, loading),
                    "+"
                }
                }
            }
        }
        { confirm().map(|(id, archive)| rsx! {
            div { class: "scrim", onclick: move |_| confirm.set(None) }
            div {
                class: "confirm",
                onclick: move |e| e.stop_propagation(),
                div { class: "confirm-t", if archive { "归档这段对话？" } else { "删除这段对话？" } }
                div { class: "confirm-h", if archive { "归档后会从列表隐藏，数据库仍保留。" } else { "删除后无法恢复。" } }
                div { class: "confirm-row",
                    button { class: "cbtn", onclick: move |_| confirm.set(None), "取消" }
                    button {
                        class: "cbtn ok",
                        onclick: move |_| {
                            start_remove_session(id.clone(), archive, sessions, active_id, messages, waiting);
                            hovered.set(None);
                            confirm.set(None);
                        },
                        "确认"
                    }
                }
            }
        }) }
        if clear_confirm() {
            div { class: "scrim", onclick: move |_| clear_confirm.set(false) }
            div {
                class: "confirm",
                onclick: move |e| e.stop_propagation(),
                div { class: "confirm-t", "清空主页对话？" }
                div { class: "confirm-h", "只清空消息，主页会保留。" }
                div { class: "confirm-row",
                    button { class: "cbtn", onclick: move |_| clear_confirm.set(false), "取消" }
                    button {
                        class: "cbtn ok",
                        onclick: move |_| {
                            clear_confirm.set(false);
                            start_clear_home(sessions, messages, loading);
                        },
                        "清空"
                    }
                }
            }
        }
        { local_confirm().map(|(kind, path, content)| {
            let is_write = kind == "write";
            let run_kind = kind.clone();
            let run_path = path.clone();
            let run_content = content.clone();
            rsx! {
                div { class: "scrim", onclick: move |_| local_confirm.set(None) }
                div {
                    class: "confirm",
                    onclick: move |e| e.stop_propagation(),
                    div { class: "confirm-t", if is_write { "写入这个文件？" } else { "用系统打开？" } }
                    div { class: "confirm-h", "{path}" }
                    div { class: "confirm-h", if is_write { "会覆盖目标文件的现有内容。" } else { "会交给系统默认程序打开。" } }
                    div { class: "confirm-row",
                        button { class: "cbtn", onclick: move |_| local_confirm.set(None), "取消" }
                        button {
                            class: "cbtn ok",
                            onclick: move |_| {
                                let kind = run_kind.clone();
                                let path = run_path.clone();
                                let content = run_content.clone();
                                let mut msg = local_msg;
                                spawn_local(async move {
                                    let result = if kind == "write" {
                                        ui_local_file_write(&path, &content)
                                            .await
                                            .map(|saved| format!("已写入：{saved}"))
                                    } else {
                                        ui_local_open_path(&path)
                                            .await
                                            .map(|_| format!("已交给系统打开：{path}"))
                                    };
                                    match result {
                                        Ok(text) => msg.set(text),
                                        Err(error) => msg.set(format!("失败：{error}")),
                                    }
                                });
                                local_confirm.set(None);
                            },
                            "确认"
                        }
                    }
                }
            }
        }) }
        if settings_open() {
            div { class: "scrim", onclick: move |_| settings_open.set(false) }
            div {
                class: "settings-panel",
                onclick: move |e| e.stop_propagation(),
                div { class: "settings-title", "{tr(lang, \"workbench\")}" }
                div { class: "settings-grid",
                    div { class: "settings-col",
                        div { class: "settings-sub", "{tr(lang, \"appearance\")}" }
                        div { class: "settings-row", span { "{tr(lang, \"theme\")}" }
                            button {
                                class: if theme_light() { "settings-toggle on" } else { "settings-toggle" },
                                onclick: move |_| {
                                    let next = !theme_light();
                                    theme_light.set(next);
                                    ui_prefs_set("ui.theme", if next { "light" } else { "dark" });
                                },
                                "{theme_label}"
                            }
                        }
                        div { class: "settings-sub", "{tr(lang, \"diagnostics\")}" }
                        div { class: "settings-row", span { "{tr(lang, \"startup_logs\")}" }
                            button {
                                class: "cbtn",
                                onclick: move |_| ui_open_logs_dir(),
                                "{tr(lang, \"open_logs\")}"
                            }
                        }
                        div { class: "settings-sub", "{tr(lang, \"language\")}" }
                        div { class: "settings-item-actions",
                            button {
                                class: if lang == Lang::Zh { "cbtn ok" } else { "cbtn" },
                                onclick: move |_| on_lang.call(Lang::Zh),
                                "简体中文"
                            }
                            button {
                                class: if lang == Lang::En { "cbtn ok" } else { "cbtn" },
                                onclick: move |_| on_lang.call(Lang::En),
                                "English"
                            }
                            button {
                                class: if lang == Lang::Ja { "cbtn ok" } else { "cbtn" },
                                onclick: move |_| on_lang.call(Lang::Ja),
                                "日本語"
                            }
                        }
                        div { class: "settings-sub", "{tr(lang, \"voice\")}" }
                        div { class: "settings-row",
                            span { "{tr(lang, \"wake\")}" }
                            button {
                                class: if wake_on() { "settings-toggle on" } else { "settings-toggle" },
                                onclick: move |_| {
                                    let next = !wake_on();
                                    wake_on.set(next);
                                    ui_prefs_set("wake.enabled", if next { "1" } else { "0" });
                                },
                                if wake_on() { "开" } else { "关" }
                            }
                        }
                        div { class: "settings-enroll",
                            input {
                                placeholder: tr(lang, "wake_word"),
                                value: "{wake_word}",
                                oninput: move |e| wake_word.set(e.value()),
                            }
                            button {
                                class: "cbtn",
                                onclick: move |_| {
                                    let word = wake_word().trim().to_string();
                                    if word.is_empty() {
                                        speaker_msg.set("唤醒词不能为空".into());
                                        return;
                                    }
                                    ui_prefs_set("wake.word", &word);
                                    speaker_msg.set(format!("唤醒词已设为：{word}"));
                                },
                                "保存"
                            }
                        }
                        div { class: "settings-sub", "{tr(lang, \"speaker\")}" }
                        div { class: "settings-row", span { "{tr(lang, \"speaker_enable\")}" }
                            button {
                                class: if speaker_on() { "settings-toggle on" } else { "settings-toggle" },
                                onclick: move |_| {
                                    let next = !speaker_on();
                                    speaker_on.set(next);
                                    let mut msg = speaker_msg;
                                    spawn_local(async move {
                                        match ui_speaker_set_enabled(next).await {
                                            Ok(()) => msg.set(if next {
                                                "声纹识别已开启".into()
                                            } else {
                                                "声纹识别已关闭".into()
                                            }),
                                            Err(e) => msg.set(format!("设置失败：{e}")),
                                        }
                                    });
                                },
                                if speaker_on() { "开" } else { "关" }
                            }
                        }
                        div { class: "settings-enroll",
                            input {
                                placeholder: tr(lang, "name"),
                                value: "{enroll_name}",
                                oninput: move |e| enroll_name.set(e.value()),
                            }
                            button {
                                class: "cbtn",
                                disabled: speaker_busy(),
                                onclick: move |_| {
                                    let name = enroll_name().trim().to_string();
                                    let name = if name.is_empty() { "我".to_string() } else { name };
                                    speaker_busy.set(true);
                                    speaker_msg.set("录音中，请对着麦克风说一句话（约 3 秒）…".into());
                                    let mut msg = speaker_msg;
                                    let mut busy = speaker_busy;
                                    let mut list = speaker_profiles;
                                    spawn_local(async move {
                                        let result = ui_speaker_enroll(&name).await;
                                        busy.set(false);
                                        match result {
                                            Ok(value) => {
                                                let enrolled = value
                                                    .get("enrolled")
                                                    .and_then(|v| v.as_bool())
                                                    .unwrap_or(false);
                                                msg.set(if enrolled {
                                                    format!("声纹已录入：{name}")
                                                } else {
                                                    "录入失败：没有捕获到有效语音".to_string()
                                                });
                                                list.set(ui_json_list("speaker_list").await);
                                            }
                                            Err(e) => msg.set(format!("录入失败：{e}")),
                                        }
                                    });
                                },
                                if speaker_busy() { "录音中…" } else { "录入" }
                            }
                        }
                        div { class: "settings-list",
                            for p in speaker_profiles() {
                                {
                                    let id = p["id"].as_i64().unwrap_or(0);
                                    let name = p["name"].as_str().unwrap_or("").to_string();
                                    let mut msg = speaker_msg;
                                    let mut list = speaker_profiles;
                                    rsx! {
                                        div { class: "settings-item",
                                            span { class: "settings-item-main", "{name}" }
                                            button {
                                                class: "cbtn",
                                                onclick: move |_| {
                                                    let mut msg = msg;
                                                    let mut list = list;
                                                    spawn_local(async move {
                                                        match ui_speaker_remove(id).await {
                                                            Ok(()) => {
                                                                msg.set("声纹已删除".into());
                                                                list.set(ui_json_list("speaker_list").await);
                                                            }
                                                            Err(e) => msg.set(format!("删除失败：{e}")),
                                                        }
                                                    });
                                                },
                                                "删除"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if !speaker_msg().is_empty() {
                            div { class: "settings-h", "{speaker_msg()}" }
                        }
                        div { class: "settings-sub", "{tr(lang, \"tts\")}" }
                        div { class: "settings-enroll",
                            input {
                                r#type: "number",
                                min: "0.8",
                                max: "1.6",
                                step: "0.05",
                                value: "{tts_speed}",
                                oninput: move |e| tts_speed.set(e.value()),
                            }
                            button {
                                class: "cbtn",
                                onclick: move |_| {
                                    let value = tts_speed().parse::<f64>().unwrap_or(1.15).clamp(0.8, 1.6);
                                    tts_speed.set(format!("{value:.2}"));
                                    ui_prefs_set("tts.speed", &format!("{value:.2}"));
                                    speaker_msg.set("语速已保存".into());
                                },
                                "{tr(lang, \"save_speed\")}"
                            }
                        }
                        div { class: "settings-h", "{tr(lang, \"speed_hint\")}" }
                    }
                    div { class: "settings-col",
                        div { class: "settings-sub", "{tr(lang, \"agent\")}" }
                        div { class: "settings-row",
                            span { "{tr(lang, \"local_agent\")}" }
                            button {
                                class: if agent_on() { "settings-toggle on" } else { "settings-toggle" },
                                onclick: move |_| {
                                    let next = !agent_on();
                                    agent_on.set(next);
                                    ui_agent_set(next);
                                },
                                if agent_on() { "开" } else { "关" }
                            }
                        }
                        div { class: "settings-row", span { "{tr(lang, \"network\")}" }
                            span { "{net_label}" }
                        }
                        div { class: "settings-row", span { "Skills / MCP" }
                            button {
                                class: "cbtn",
                                onclick: move |_| agent_panel_open.set(!agent_panel_open()),
                                if agent_panel_open() { "收起 ▴" } else { "展开 ▾" }
                            }
                        }
                        if agent_panel_open() {
                            div { class: "settings-sub", "{tr(lang, \"skills_auto\")}" }
                            for s in skills() {
                                div { class: "settings-h", "· {s[\"name\"].as_str().unwrap_or(\"\")} — {s[\"desc\"].as_str().unwrap_or(\"\")}" }
                            }
                            div { class: "settings-sub", "{tr(lang, \"mcp_servers\")}" }
                            for m in mcp_servers() {
                                div { class: "settings-row",
                                    span { "{m[\"name\"].as_str().unwrap_or(\"\")}" }
                                    button {
                                        class: "cbtn",
                                        onclick: {
                                            let name = m["name"].as_str().unwrap_or("").to_string();
                                            let mut mc = mcp_servers;
                                            move |_| {
                                                ui_mcp_remove(&name);
                                                let mut mc2 = mc;
                                                spawn_local(async move { mc2.set(ui_json_list("mcp_list").await); });
                                            }
                                        },
                                        "移除"
                                    }
                                }
                            }
                            div { class: "settings-enroll",
                                input { placeholder: "名称", value: "{mcp_name}", oninput: move |e| mcp_name.set(e.value()) }
                                input { placeholder: "命令", value: "{mcp_cmd}", oninput: move |e| mcp_cmd.set(e.value()) }
                            }
                            div { class: "settings-enroll",
                                input { placeholder: "参数（空格分隔）", value: "{mcp_args}", oninput: move |e| mcp_args.set(e.value()) }
                                button {
                                    class: "cbtn",
                                    onclick: move |_| {
                                        let n = mcp_name().trim().to_string();
                                        let c = mcp_cmd().trim().to_string();
                                        if n.is_empty() || c.is_empty() { return; }
                                        ui_mcp_add(&n, &c, &mcp_args());
                                        mcp_name.set(String::new()); mcp_cmd.set(String::new()); mcp_args.set(String::new());
                                        let mut mc = mcp_servers;
                                        spawn_local(async move { mc.set(ui_json_list("mcp_list").await); });
                                    },
                                    "添加"
                                }
                            }
                        }
                    }
                    div { class: "settings-col",
                        div { class: "settings-sub", "{tr(lang, \"model_tools\")}" }
                        div { class: "settings-sub", "{tr(lang, \"base_model\")}" }
                        div { class: "settings-h", "{tr(lang, \"model_hint\")}" }
                        div { class: "settings-list",
                            for m in chat_models() {
                                {
                                    let name = m["name"].as_str().unwrap_or("model").to_string();
                                    let path = m["path"].as_str().unwrap_or("").to_string();
                                    let size = m["size"].as_u64().unwrap_or(0);
                                    let supported = m["supported"].as_bool().unwrap_or(false);
                                    let active = m["active"].as_bool().unwrap_or(false);
                                    let reason = m["reason"].as_str().unwrap_or("").to_string();
                                    let use_path = path.clone();
                                    rsx! {
                                        div { class: "settings-item",
                                            span { class: "settings-item-main", "{name} · {format_size(size)}" }
                                            div { class: "settings-item-actions",
                                                if active {
                                                    span { class: "settings-note", "{tr(lang, \"current\")}" }
                                                } else if supported {
                                                    button {
                                                        class: "cbtn",
                                                        onclick: move |_| {
                                                            let path = use_path.clone();
                                                            let mut cm = chat_models;
                                                            let mut current = chat_model_path;
                                                            let mut msg = chat_model_msg;
                                                            spawn_local(async move {
                                                                match ui_chat_model_set(&path).await {
                                                                    Ok(saved) => {
                                                                        current.set(saved);
                                                                        msg.set("已切换聊天模型".into());
                                                                        cm.set(ui_json_list("chat_model_list").await);
                                                                    }
                                                                    Err(error) => msg.set(format!("切换失败：{error}")),
                                                                }
                                                            });
                                                        },
                                                        "{tr(lang, \"use_model\")}"
                                                    }
                                                } else {
                                                    span { class: "settings-note", "{tr(lang, \"unsupported\")}：{reason}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        div { class: "settings-enroll",
                            input {
                                placeholder: tr(lang, "custom_path"),
                                value: "{chat_model_input}",
                                oninput: move |e| chat_model_input.set(e.value()),
                            }
                            button {
                                class: "cbtn",
                                onclick: move |_| {
                                    let path = chat_model_input().trim().to_string();
                                    let mut cm = chat_models;
                                    let mut current = chat_model_path;
                                    let mut msg = chat_model_msg;
                                    spawn_local(async move {
                                        match ui_chat_model_set(&path).await {
                                            Ok(saved) => {
                                                current.set(saved);
                                                msg.set("已应用模型路径".into());
                                                cm.set(ui_json_list("chat_model_list").await);
                                            }
                                            Err(error) => msg.set(format!("不可用：{error}")),
                                        }
                                    });
                                },
                                "{tr(lang, \"apply\")}"
                            }
                            button {
                                class: "cbtn",
                                onclick: move |_| {
                                    let mut cm = chat_models;
                                    let mut current = chat_model_path;
                                    let mut input = chat_model_input;
                                    let mut msg = chat_model_msg;
                                    spawn_local(async move {
                                        let _ = ui_chat_model_set("").await;
                                        current.set(String::new());
                                        input.set(String::new());
                                        msg.set("已恢复默认模型".into());
                                        cm.set(ui_json_list("chat_model_list").await);
                                    });
                                },
                                "{tr(lang, \"default\")}"
                            }
                        }
                        if !chat_model_msg().is_empty() {
                            div { class: "settings-h", "{chat_model_msg}" }
                        }
                        div { class: "settings-row",
                            span { "{tr(lang, \"advisor\")}" }
                            button {
                                class: if api_on() { "settings-toggle on" } else { "settings-toggle" },
                                onclick: move |_| {
                                    let next = !api_on();
                                    api_on.set(next);
                                    ui_prefs_set("api.enabled", if next { "1" } else { "0" });
                                },
                                if api_on() { "开" } else { "关" }
                            }
                        }
                        div { class: "settings-field",
                            input { placeholder: tr(lang, "api_base"), value: "{api_base}", oninput: move |e| api_base.set(e.value()) }
                        }
                        div { class: "settings-field",
                            input { placeholder: "API Key", r#type: "password", value: "{api_key}", oninput: move |e| api_key.set(e.value()) }
                        }
                        div { class: "settings-field",
                            input { placeholder: tr(lang, "api_model"), value: "{api_model}", oninput: move |e| api_model.set(e.value()) }
                        }
                        div { class: "settings-enroll",
                            button {
                                class: "cbtn",
                                onclick: move |_| {
                                    ui_prefs_set("api.base_url", api_base().trim());
                                    ui_prefs_set("api.key", api_key().trim());
                                    ui_prefs_set("api.model", api_model().trim());
                                    speaker_msg.set("在线模型设置已保存".into());
                                },
                                "保存"
                            }
                            button {
                                class: "cbtn",
                                onclick: move |_| {
                                    let base = api_base(); let key = api_key(); let model = api_model();
                                    let mut msg = speaker_msg;
                                    msg.set("正在测试连接…".into());
                                    spawn_local(async move {
                                        match ui_api_test(&base, &key, &model).await {
                                            Ok(text) => msg.set(text),
                                            Err(e) => msg.set(format!("测试失败：{e}")),
                                        }
                                    });
                                },
                                "{tr(lang, \"test\")}"
                            }
                        }
                        div { class: "settings-row", span { "{tr(lang, \"weather\")}" }
                            button {
                                class: if weather_on() { "settings-toggle on" } else { "settings-toggle" },
                                onclick: move |_| {
                                    let next = !weather_on();
                                    weather_on.set(next);
                                    ui_prefs_set("tools.weather", if next { "1" } else { "0" });
                                },
                                if weather_on() { "开" } else { "关" }
                            }
                        }
                        div { class: "settings-row", span { "{tr(lang, \"search\")}" }
                            button {
                                class: if search_on() { "settings-toggle on" } else { "settings-toggle" },
                                onclick: move |_| {
                                    let next = !search_on();
                                    search_on.set(next);
                                    ui_prefs_set("tools.search", if next { "1" } else { "0" });
                                },
                                if search_on() { "开" } else { "关" }
                            }
                        }
                        div { class: "settings-sub", "{tr(lang, \"todos\")}" }
                        div { class: "settings-enroll",
                            input {
                                placeholder: tr(lang, "new_todo"),
                                value: "{todo_input}",
                                oninput: move |e| todo_input.set(e.value()),
                            }
                        }
                        div { class: "settings-enroll",
                            DateTimePicker { value: todo_due, placeholder: tr(lang, "reminder") }
                            button {
                                class: "cbtn",
                                onclick: move |_| {
                                    let c = todo_input().trim().to_string();
                                    if c.is_empty() { return; }
                                    let due = parse_datetime_ms(todo_due().trim());
                                    todo_input.set(String::new());
                                    todo_due.set(String::new());
                                    let mut list = todo_rows;
                                    spawn_local(async move {
                                        let _ = ui_todo_add(&c, due).await;
                                        list.set(ui_todo_items().await);
                                    });
                                },
                                "添加"
                            }
                        }
                        div { class: "settings-list",
                            for t in todo_rows() {
                                {
                                    let id = t["id"].as_str().unwrap_or("").to_string();
                                    let content = t["content"].as_str().unwrap_or("").to_string();
                                    let content_edit = content.clone();
                                    let due_at = t["due_at"].as_i64();
                                    let due_text = due_at.map(format_session_time).unwrap_or_default();
                                    let editing = todo_edit_id() == id;
                                    let edit_id = id.clone();
                                    let done_id = id.clone();
                                    let remove_id = id.clone();
                                    let save_id = id.clone();
                                    rsx! {
                                        if editing {
                                            div { class: "settings-item editing",
                                                div { class: "settings-enroll",
                                                    input {
                                                        placeholder: tr(lang, "todo_content"),
                                                        value: "{todo_edit_content}",
                                                        oninput: move |e| todo_edit_content.set(e.value()),
                                                    }
                                                }
                                                div { class: "settings-enroll",
                                                    DateTimePicker { value: todo_edit_due, placeholder: tr(lang, "reminder") }
                                                }
                                                div { class: "settings-item-actions",
                                                    button {
                                                        class: "cbtn ok",
                                                        onclick: move |_| {
                                                            let id = save_id.clone();
                                                            let content = todo_edit_content().trim().to_string();
                                                            if content.is_empty() { return; }
                                                            let due = parse_datetime_ms(todo_edit_due().trim());
                                                            let mut rows = todo_rows;
                                                            let mut edit = todo_edit_id;
                                                            spawn_local(async move {
                                                                let _ = ui_todo_update(&id, &content, due).await;
                                                                edit.set(String::new());
                                                                rows.set(ui_todo_items().await);
                                                            });
                                                        },
                                                        "保存"
                                                    }
                                                    button {
                                                        class: "cbtn",
                                                        onclick: move |_| todo_edit_id.set(String::new()),
                                                        "取消"
                                                    }
                                                }
                                            }
                                        } else {
                                            div { class: "settings-item",
                                                span { class: "settings-item-main",
                                                    "{content}"
                                                    if !due_text.is_empty() {
                                                        span { class: "settings-item-due", " · {due_text}" }
                                                    }
                                                }
                                                div { class: "settings-item-actions",
                                                    button {
                                                        class: "cbtn",
                                                        onclick: move |_| {
                                                            todo_edit_id.set(edit_id.clone());
                                                            todo_edit_content.set(content_edit.clone());
                                                            todo_edit_due.set(due_at.map(datetime_local_value).unwrap_or_default());
                                                        },
                                                        "编辑"
                                                    }
                                                    button {
                                                        class: "cbtn",
                                                        onclick: move |_| {
                                                            let id = done_id.clone();
                                                            let mut rows = todo_rows;
                                                            spawn_local(async move {
                                                                let _ = ui_todo_done(&id, true).await;
                                                                rows.set(ui_todo_items().await);
                                                            });
                                                        },
                                                        "完成"
                                                    }
                                                    button {
                                                        class: "cbtn",
                                                        onclick: move |_| {
                                                            let id = remove_id.clone();
                                                            let mut rows = todo_rows;
                                                            spawn_local(async move {
                                                                let _ = ui_todo_remove(&id).await;
                                                                rows.set(ui_todo_items().await);
                                                            });
                                                        },
                                                        "删除"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        div { class: "settings-sub", "{tr(lang, \"alarms\")}" }
                        div { class: "settings-enroll",
                            input {
                                placeholder: tr(lang, "alarm_content"),
                                value: "{alarm_label}",
                                oninput: move |e| alarm_label.set(e.value()),
                            }
                            DateTimePicker { value: alarm_at, placeholder: tr(lang, "choose_datetime") }
                        }
                        div { class: "settings-enroll",
                            button {
                                class: "cbtn",
                                onclick: move |_| {
                                    let label = alarm_label().trim().to_string();
                                    if label.is_empty() {
                                        speaker_msg.set("日程内容不能为空".into());
                                        return;
                                    }
                                    let Some(at_ms) = parse_datetime_ms(alarm_at().trim()) else {
                                        speaker_msg.set("请选择日程时间".into());
                                        return;
                                    };
                                    let editing = alarm_edit_id();
                                    let mut msg = speaker_msg;
                                    let mut list = alarms;
                                    let mut input = alarm_label;
                                    let mut at_input = alarm_at;
                                    let mut edit = alarm_edit_id;
                                    spawn_local(async move {
                                        let result = if editing.is_empty() {
                                            ui_alarm_add(&label, at_ms).await
                                        } else {
                                            ui_alarm_update(&editing, &label, at_ms).await
                                        };
                                        match result {
                                            Ok(()) => {
                                                input.set(String::new());
                                                at_input.set(String::new());
                                                edit.set(String::new());
                                                list.set(ui_json_list("alarm_list").await);
                                                msg.set(if editing.is_empty() {
                                                    format!("已添加日程：{label}")
                                                } else {
                                                    format!("已修改日程：{label}")
                                                });
                                            }
                                            Err(e) => msg.set(format!("保存失败：{e}")),
                                        }
                                    });
                                },
                                "{alarm_submit_label}"
                            }
                            if !alarm_edit_id().is_empty() {
                                button {
                                    class: "cbtn",
                                    onclick: move |_| {
                                        alarm_edit_id.set(String::new());
                                        alarm_label.set(String::new());
                                        alarm_at.set(String::new());
                                    },
                                    "取消"
                                }
                            }
                        }
                        div { class: "settings-list",
                            for a in alarms() {
                                {
                                    let id = a["id"].as_str().unwrap_or("").to_string();
                                    let label = a["label"].as_str().unwrap_or("").to_string();
                                    let at_ms = a["at_ms"].as_i64().unwrap_or(0);
                                    let label_display = label.clone();
                                    let label_edit = label.clone();
                                    let edit_id = id.clone();
                                    let remove_id = id.clone();
                                    rsx! {
                                        div { class: "settings-item",
                                            span { class: "settings-item-main", "{label_display} · {format_session_time(at_ms)}" }
                                            div { class: "settings-item-actions",
                                                button {
                                                    class: "cbtn",
                                                    onclick: move |_| {
                                                        alarm_edit_id.set(edit_id.clone());
                                                        alarm_label.set(label_edit.clone());
                                                        alarm_at.set(datetime_local_value(at_ms));
                                                    },
                                                    "编辑"
                                                }
                                                button {
                                                    class: "cbtn",
                                                    onclick: move |_| {
                                                        let id = remove_id.clone();
                                                        let mut list = alarms;
                                                        spawn_local(async move {
                                                            let _ = ui_alarm_remove(&id).await;
                                                            list.set(ui_json_list("alarm_list").await);
                                                        });
                                                    },
                                                    "删除"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        div { class: "settings-sub", "{tr(lang, \"local_control\")}" }
                        div { class: "settings-h", "{tr(lang, \"local_hint\")}" }
                        div { class: "settings-enroll",
                            input {
                                placeholder: tr(lang, "roots"),
                                value: "{local_roots}",
                                oninput: move |e| local_roots.set(e.value()),
                            }
                            button {
                                class: "cbtn",
                                onclick: move |_| {
                                    ui_prefs_set("tools.fs_roots", local_roots().trim());
                                    local_msg.set("目录白名单已保存".into());
                                },
                                "{tr(lang, \"save_roots\")}"
                            }
                        }
                        div { class: "settings-field",
                            input {
                                placeholder: tr(lang, "path"),
                                value: "{local_path}",
                                oninput: move |e| local_path.set(e.value()),
                            }
                        }
                        div { class: "settings-field",
                            textarea {
                                class: "settings-textarea",
                                placeholder: tr(lang, "write_content"),
                                value: "{local_content}",
                                oninput: move |e| local_content.set(e.value()),
                            }
                        }
                        div { class: "settings-enroll",
                            button {
                                class: "cbtn",
                                onclick: move |_| {
                                    let path = local_path().trim().to_string();
                                    if path.is_empty() {
                                        local_msg.set("请先填写路径".into());
                                        return;
                                    }
                                    let mut msg = local_msg;
                                    let mut content = local_content;
                                    spawn_local(async move {
                                        match ui_local_file_read(&path).await {
                                            Ok(text) => {
                                                content.set(text);
                                                msg.set(format!("已读取：{path}"));
                                            }
                                            Err(error) => msg.set(format!("读取失败：{error}")),
                                        }
                                    });
                                },
                                "{tr(lang, \"read\")}"
                            }
                            button {
                                class: "cbtn",
                                onclick: move |_| {
                                    let path = local_path().trim().to_string();
                                    if path.is_empty() {
                                        local_msg.set("请先填写路径".into());
                                        return;
                                    }
                                    local_confirm.set(Some(("write".into(), path, local_content())));
                                },
                                "{tr(lang, \"write\")}"
                            }
                            button {
                                class: "cbtn",
                                onclick: move |_| {
                                    let path = local_path().trim().to_string();
                                    if path.is_empty() {
                                        local_msg.set("请先填写路径".into());
                                        return;
                                    }
                                    local_confirm.set(Some(("open".into(), path, String::new())));
                                },
                                "{tr(lang, \"open\")}"
                            }
                        }
                        if !local_msg().is_empty() {
                            div { class: "settings-h", "{local_msg}" }
                        }
                    }
                }
                div { class: "settings-footer",
                    button { class: "cbtn", onclick: move |_| settings_open.set(false), "{tr(lang, \"close\")}" }
                }
            }
        }
    }
}

#[component]
fn TitleBar(lang: Lang) -> Element {
    rsx! {
        header {
            class: "titlebar",
            "data-tauri-drag-region": "true",
            ondblclick: move |_| tauri_call("toggleMaximize"),
            button {
                class: "wc",
                title: tr(lang, "minimize"),
                onclick: move |_| tauri_call("minimize"),
                "─"
            }
            button {
                class: "wc",
                title: tr(lang, "maximize"),
                onclick: move |_| tauri_call("toggleMaximize"),
                "▢"
            }
            button {
                class: "wc",
                title: tr(lang, "close_window"),
                onclick: move |_| tauri_call("close"),
                "✕"
            }
        }
    }
}

#[component]
fn Orb(state: Signal<String>) -> Element {
    use_effect(move || {
        let js = "(function(){var n=0,t=setInterval(function(){\
            if(window.__zhimoOrb){clearInterval(t);window.__zhimoOrb.mount('zhimo-orb',200);}\
            else if(++n>200){clearInterval(t);}} ,30);})()";
        let _ = js_sys::eval(js);
    });
    use_effect(move || {
        let s = state();
        let _ = js_sys::eval(&format!(
            "window.__zhimoOrb && window.__zhimoOrb.setState('{s}')"
        ));
    });
    rsx! {
        div { class: "orb-stage",
            canvas { id: "zhimo-orb" }
        }
    }
}

/// 左侧功能栏：最近三行渐隐文字。语音状态作为最新一行融入其中，不另设栏。
#[component]
fn StatusTicker(ticker: Signal<Vec<TickerLine>>, extra: Option<TickerLine>) -> Element {
    let mut all = ticker();
    if let Some(line) = extra {
        all.push(line);
    }
    let n = all.len();
    let start = n.saturating_sub(3);
    rsx! {
        div { class: "ticker-wrap",
            div { class: "ticker",
                for (i, line) in all[start..].iter().enumerate() {
                    {
                        let idx = start + i;
                        let cls = if idx + 1 == n {
                            "sline focus"
                        } else if idx + 2 == n {
                            "sline blur"
                        } else {
                            "sline dim"
                        };
                        rsx! {
                            div { class: cls,
                                span { class: "sline-text", "{line.text}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn copy_text(text: &str) {
    let esc = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
    let _ = js_sys::eval(&format!(
        "(function(){{var s={esc};try{{navigator.clipboard.writeText(s);}}catch(e){{\
         var a=document.createElement('textarea');a.value=s;document.body.appendChild(a);\
         a.select();try{{document.execCommand('copy');}}catch(_){{}}a.remove();}}}})()"
    ));
}

#[cfg(target_arch = "wasm32")]
fn focus_composer() {
    let _ = js_sys::eval(
        "(function(){var c=document.getElementById('zhimo-composer');if(c)c.focus();})()",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn focus_composer() {}

/// 待确认的破坏性操作：edit=false 删除，edit=true 从该条起修改。
#[derive(Clone, Copy, PartialEq)]
struct ConfirmReq {
    idx: usize,
    edit: bool,
}

/// 单条消息：气泡 + 悬停操作（复制 / 重答 / 编辑 / 删除）。
#[component]
fn MsgRow(
    index: usize,
    m: Msg,
    total: usize,
    messages: Signal<Vec<Msg>>,
    waiting: Signal<bool>,
    draft: Signal<String>,
    orb: Signal<String>,
    model: Signal<String>,
    loading: Signal<bool>,
    confirm: Signal<Option<ConfirmReq>>,
) -> Element {
    let old = index + 3 < total;
    let mut class = String::from("bubble ");
    class.push_str(if m.user { "user " } else { "zhimo " });
    if m.bc {
        class.push_str("bc ");
    }
    if old {
        class.push_str("old");
    }
    let think_node = m.think.clone().map(|t| {
        rsx! {
            details { class: "think",
                summary { "思考过程" }
                p { "{t}" }
            }
        }
    });
    let plain = m
        .text
        .trim_start_matches("[bc]")
        .trim_end_matches("[/bc]")
        .to_string();
    // Inline typing dots appended to the streaming assistant text (no extra row).
    let streaming = waiting() && !m.user && index + 1 == total;

    let copy = {
        let text = plain.clone();
        move |_| copy_text(&text)
    };
    let ask_edit = {
        let mut confirm = confirm;
        move |_| confirm.set(Some(ConfirmReq { idx: index, edit: true }))
    };
    let ask_del = {
        let mut confirm = confirm;
        move |_| confirm.set(Some(ConfirmReq { idx: index, edit: false }))
    };
    // 重答：回到该问题处，走与正常发送完全相同的链路
    let regen = {
        let mut msgs = messages;
        let mut orb = orb;
        let mut waiting = waiting;
        let loading = loading;
        let model = model;
        move |_| {
            if waiting() || loading() {
                return;
            }
            let mut q = None;
            {
                let list = msgs.read();
                let mut j = index;
                while j > 0 {
                    j -= 1;
                    if list[j].user {
                        q = Some((j, list[j].text.clone()));
                        break;
                    }
                }
            }
            let Some((j, text)) = q else { return };
            msgs.write().truncate(j);
            dispatch(text, msgs, orb, waiting, loading, model);
        }
    };

    rsx! {
        div { class: if m.user { "mrow end" } else { "mrow start" },
            if !m.user {
                div { class: "acts",
                    button { class: "act", title: "复制", onclick: copy, "⧉" }
                    button { class: "act", title: "重答", onclick: regen, "↺" }
                    button { class: "act", title: "删除", onclick: ask_del, "✕" }
                }
            }
            div { class,
                {think_node}
                "{plain}"
                if streaming {
                    span { class: "inline-typing", i {} i {} i {} }
                }
            }
            if m.user {
                div { class: "acts",
                    button { class: "act", title: "编辑", onclick: ask_edit, "✎" }
                    button { class: "act", title: "删除", onclick: ask_del, "✕" }
                }
            }
        }
    }
}

#[component]
fn Dialogue(
    messages: Signal<Vec<Msg>>,
    waiting: Signal<bool>,
    draft: Signal<String>,
    orb: Signal<String>,
    model: Signal<String>,
    loading: Signal<bool>,
    voice_active: Signal<bool>,
    voice_phase: Signal<String>,
    voice_message: Signal<String>,
    voice_level: Signal<f32>,
    lang: Lang,
) -> Element {
    use_effect(move || {
        let _ = messages();
        let _ = waiting();
        let _ = js_sys::eval(
            "(function(){var f=function(){var t=document.getElementById('zhimo-thread');\
             if(t){t.scrollLeft=0;t.scrollTop=t.scrollHeight;}};requestAnimationFrame(f);})()",
        );
    });
    let total = messages().len();
    let mut confirm = use_signal(|| None::<ConfirmReq>);
    let pending = confirm();
    rsx! {
        div { id: "zhimo-dialogue", class: "dialogue-stage",
            div {
                id: "zhimo-thread",
                class: "thread",
                for (i, m) in messages().iter().enumerate() {
                    MsgRow {
                        key: "{i}",
                        index: i,
                        m: m.clone(),
                        total,
                        messages,
                        waiting,
                        draft,
                        orb,
                        model,
                        loading,
                        confirm,
                    }
                }
            }
            { (messages().is_empty() && !waiting()).then(|| rsx! {
                div { class: "empty-chat",
                    div { class: "empty-chat-t", "{tr(lang, \"empty_chat\")}" }
                }
            }) }
            if voice_active() && voice_phase() != "loading" {
                div {
                    class: if voice_phase() == "speaking" || voice_phase() == "greeting" { "voice-overlay speaking" } else { "voice-overlay" },
                    aria_label: "{voice_message()}",
                    div { class: "voice-wave",
                        for (i, scale) in [0.45f32, 0.72, 1.0, 0.58, 0.86].iter().enumerate() {
                            span {
                                style: "height: {14 + (voice_level() * 34.0 * *scale) as i32}px; animation-duration: {900 - (voice_level() * 520.0) as i32 + i as i32 * 37}ms; animation-delay: -{i as i32 * 83}ms; opacity: {0.4 + voice_level() * 0.6};"
                            }
                        }
                    }
                    button {
                        class: "voice-overlay-exit",
                        aria_label: tr(lang, "exit_voice"),
                        title: tr(lang, "exit_voice"),
                        onclick: move |_| invoke_voice("voice_stop", "{}"),
                        svg {
                            view_box: "0 0 16 16",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "1.4",
                            stroke_linecap: "round",
                            path { d: "M4 4l8 8M12 4l-8 8" }
                        }
                    }
                }
            }
        }
        { pending.map(|c| rsx! {
            div { class: "scrim", onclick: move |_| confirm.set(None) }
            div {
                class: "confirm",
                onclick: move |e| e.stop_propagation(),
                div { class: "confirm-t",
                    if c.edit { "修改这条消息？" } else { "删除这条消息？" }
                }
                div { class: "confirm-h",
                    if c.edit {
                        "这条之后的对话会被移除，原文放回输入框。"
                    } else {
                        "删除后无法恢复。"
                    }
                }
                div { class: "confirm-row",
                    button {
                        class: "cbtn",
                        onclick: move |_| confirm.set(None),
                        "取消"
                    }
                    button {
                        class: "cbtn ok",
                        onclick: move |_| {
                            if c.edit {
                                let text = {
                                    let list = messages.read();
                                    list.get(c.idx).map(|m| m.text.clone()).unwrap_or_default()
                                };
                                messages.write().truncate(c.idx);
                                draft.set(text);
                                focus_composer();
                            } else if c.idx < messages().len() {
                                messages.write().remove(c.idx);
                            }
                            confirm.set(None);
                        },
                        "确认"
                    }
                }
            }
        }) }
    }
}

/// 打断后丢弃尚未落笔的空占位气泡，避免聊天气泡里留下空白行。
fn drop_pending_placeholder(mut messages: Signal<Vec<Msg>>) {
    let mut list = messages.write();
    if let Some(last) = list.last() {
        if !last.user && last.text.trim().is_empty() {
            list.pop();
        }
    }
}

/// 统一的发送链路：入列 → 铃声 → 思考态 → 调后端（重答也走这里）。
fn dispatch(
    text: String,
    mut messages: Signal<Vec<Msg>>,
    mut orb: Signal<String>,
    mut waiting: Signal<bool>,
    loading: Signal<bool>,
    model: Signal<String>,
) {
    if waiting() || loading() {
        return;
    }
    messages.push(Msg { text: text.clone(), user: true, bc: false, think: None });
    // Streaming placeholder: token deltas append here until the final reply lands.
    messages.push(Msg { text: String::new(), user: false, bc: false, think: None });
    play(TICK_JS);
    orb.set("solving".into());
    waiting.set(true);
    if !invoke_send(text, model(), messages, orb, waiting) {
        // 浏览器预览或无后端：本地占位回复
        #[cfg(target_arch = "wasm32")]
        {
            use wasm_bindgen::prelude::*;
            let mut m2 = messages;
            let mut o2 = orb;
            let mut w2 = waiting;
            let cb = Closure::once(move || on_reply(&mut m2, &mut o2, &mut w2, "在听。"));
            let _ = js_sys::Reflect::set(
                &js_sys::global(),
                &JsValue::from_str("__zhimo_fallback"),
                cb.as_ref().unchecked_ref(),
            );
            cb.forget();
            later_ms(600, "fallback");
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            waiting.set(false);
        }
    }
}

fn do_send(
    messages: Signal<Vec<Msg>>,
    mut draft: Signal<String>,
    orb: Signal<String>,
    waiting: Signal<bool>,
    loading: Signal<bool>,
    model: Signal<String>,
) {
    let text = draft().trim().to_string();
    if text.is_empty() || waiting() || loading() {
        return;
    }
    draft.set(String::new());
    dispatch(text, messages, orb, waiting, loading, model);
}

const SETTINGS_KEY: &str = "zhimo.settings.v1";

#[cfg(target_arch = "wasm32")]
fn home_greeting() -> String {
    let clock = js_sys::eval(
        "(function(){var d=new Date();function p(n){return (n<10?'0':'')+n;}return p(d.getHours())+':'+p(d.getMinutes());})()",
    )
    .ok()
    .and_then(|v| v.as_string())
    .unwrap_or_else(|| "现在".into());
    format!("现在是{clock}，正在开始准备和你交流")
}

#[cfg(not(target_arch = "wasm32"))]
fn home_greeting() -> String {
    "现在是现在，正在开始准备和你交流".into()
}

#[cfg(target_arch = "wasm32")]
fn load_model() -> String {
    let js = format!(
        "(function(){{try{{var s=JSON.parse(localStorage.getItem('{SETTINGS_KEY}')||'{{}}');\
         return s.model==='tiny'||s.model==='medium'?s.model:'auto';}}catch(e){{return 'auto';}}}})()"
    );
    js_sys::eval(&js)
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_else(|| "auto".into())
}

#[cfg(not(target_arch = "wasm32"))]
fn load_model() -> String {
    "auto".into()
}

fn composer_try_send(
    messages: Signal<Vec<Msg>>,
    draft: Signal<String>,
    orb: Signal<String>,
    waiting: Signal<bool>,
    loading: Signal<bool>,
    model: Signal<String>,
    mut interrupt_pending: Signal<Option<String>>,
) {
    if waiting() {
        let t = draft().trim().to_string();
        if !t.is_empty() {
            interrupt_pending.set(Some(t));
        }
        return;
    }
    do_send(messages, draft, orb, waiting, loading, model);
}

#[component]
fn Composer(
    messages: Signal<Vec<Msg>>,
    draft: Signal<String>,
    orb: Signal<String>,
    waiting: Signal<bool>,
    loading: Signal<bool>,
    model: Signal<String>,
    voice_active: Signal<bool>,
    active_id: Signal<String>,
    voice_phase: Signal<String>,
    lang: Lang,
) -> Element {
    let busy = voice_phase() == "loading";
    let mut interrupt_pending = use_signal(|| None::<String>);
    let btn_class = if busy { "voice-btn loading" } else if voice_active() { "voice-btn on" } else { "voice-btn" };
    let btn_title = if busy {
        tr(lang, "cancel_loading")
    } else if voice_active() {
        tr(lang, "stop_voice")
    } else {
        tr(lang, "start_voice")
    };
    let send_title = if waiting() {
        tr(lang, "interrupt_send")
    } else {
        tr(lang, "send")
    };
    let start_voice = move |_| {
        // While loading, the only valid action is cancel.
        if busy {
            invoke_voice("voice_stop", "{}");
            return;
        }
        if voice_active() {
            invoke_voice("voice_stop", "{}");
            return;
        }
        let raw = active_id();
        let session_id = if raw.is_empty() { "home".to_string() } else { raw };
        invoke_voice(
            "voice_start",
            &serde_json::json!({ "sessionId": session_id, "greet": session_id == "home" })
                .to_string(),
        );
    };
    rsx! {
        div { class: "composer",
            button {
                class: "{btn_class}",
                title: "{btn_title}",
                aria_label: tr(lang, "voice_chat"),
                onclick: start_voice,
                if busy {
                    span { class: "voice-spinner" }
                } else {
                    svg {
                        view_box: "0 0 16 16",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "1.35",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        path { d: "M8 2.2a2 2 0 0 0-2 2v3.2a2 2 0 0 0 4 0V4.2a2 2 0 0 0-2-2Z" }
                        path { d: "M4.2 7.4a3.8 3.8 0 0 0 7.6 0M8 11.2v2.6M6.2 13.8h3.6" }
                    }
                }
            }
            input {
                id: "zhimo-composer",
                name: "message",
                value: "{draft}",
                placeholder: tr(lang, "composer"),
                oninput: move |e| draft.set(e.value()),
                onkeydown: move |e| {
                    if e.key() == Key::Enter {
                        composer_try_send(messages, draft, orb, waiting, loading, model, interrupt_pending);
                    }
                },
            }
            button {
                class: "send",
                title: send_title,
                onclick: move |_| composer_try_send(messages, draft, orb, waiting, loading, model, interrupt_pending),
                svg {
                    view_box: "0 0 16 16",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.6",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    path { d: "M2.5 8h10" }
                    path { d: "M8.5 3.5 13 8l-4.5 4.5" }
                }
            }
        }
        if let Some(text) = interrupt_pending() {
            div { class: "scrim", onclick: move |_| interrupt_pending.set(None) }
            div {
                class: "confirm",
                onclick: move |e| e.stop_propagation(),
                div { class: "confirm-t", "打断当前回答？" }
                div { class: "confirm-h", "将停止正在生成的回答，并发送：{text}" }
                div { class: "confirm-row",
                    button { class: "cbtn", onclick: move |_| interrupt_pending.set(None), "取消" }
                    button {
                        class: "cbtn ok",
                        onclick: move |_| {
                            bump_reply_generation();
                            ui_interrupt();
                            waiting.set(false);
                            interrupt_pending.set(None);
                            draft.set(String::new());
                            drop_pending_placeholder(messages);
                            dispatch(text.clone(), messages, orb, waiting, loading, model);
                        },
                        "打断并发送"
                    }
                }
            }
        }
    }
}
