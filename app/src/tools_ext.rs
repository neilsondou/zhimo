//! P10 extended local tools: todo read-back, read-only file access under
//! configured roots, foreground-window title, and gated network tools
//! (weather / web search). Network tools are OFF by default to preserve the
//! pure-local constraint; the user enables them explicitly in prefs.

const FS_ROOTS_KEY: &str = "tools.fs_roots";
const FILE_READ_LIMIT: usize = 8000;
const DIR_LIST_LIMIT: usize = 60;

fn fs_roots() -> Vec<std::path::PathBuf> {
    crate::prefs::get_or(FS_ROOTS_KEY, "")
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|s| std::fs::canonicalize(s).ok())
        .collect()
}

fn escapes(path: &std::path::Path) -> bool {
    path.components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
}

/// Read-only file listing/reading restricted to the whitelisted roots.
pub(crate) fn file_context(text: &str) -> Option<String> {
    if !["文件", "目录", "文件夹", "读取", "列出", "打开"].iter().any(|w| text.contains(w)) {
        return None;
    }
    let roots = fs_roots();
    if roots.is_empty() {
        return Some("还没有配置允许读取的目录（设置里的文件白名单，用分号分隔绝对路径）。".into());
    }
    let mut target = text.to_string();
    for w in ["帮我", "读取", "读一下", "查看", "列出", "看一下", "看看", "打开"] {
        target = target.replace(w, " ");
    }
    for w in ["里面的", "里的", "里面", "下的", "下面", "中的", "文件夹", "目录", "文件"] {
        target = target.replace(w, " ");
    }
    let target = target
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| c == '。' || c == '，' || c == '：' || c == '"' || c == '\'')
        .to_string();
    if target.is_empty() {
        let names: Vec<String> = roots
            .iter()
            .map(|r| format!("{}：{}", r.display(), list_dir(r)))
            .collect();
        return Some(format!("允许读取的目录：{}", names.join("\n")));
    }
    let requested = std::path::PathBuf::from(&target);
    if escapes(&requested) {
        return Some("出于安全考虑，不能读取上级目录。".into());
    }
    let candidate = if requested.is_absolute() {
        requested
    } else {
        match roots.iter().map(|r| r.join(&requested)).find(|p| p.exists()) {
            Some(p) => p,
            None => return Some("没有找到这个文件或目录。".into()),
        }
    };
    if !candidate.exists() {
        return Some("没有找到这个文件或目录。".into());
    }
    let Ok(canonical) = std::fs::canonicalize(&candidate) else {
        return Some("无法解析该路径。".into());
    };
    if escapes(&canonical) || !roots.iter().any(|r| canonical.starts_with(r)) {
        return Some("这个路径不在允许读取的目录内。".into());
    }
    if canonical.is_dir() {
        return Some(format!("{}：{}", canonical.display(), list_dir(&canonical)));
    }
    let bytes = match std::fs::read(&canonical) {
        Ok(b) => b,
        Err(_) => return Some("读取文件失败。".into()),
    };
    let body: String = String::from_utf8_lossy(&bytes).chars().take(FILE_READ_LIMIT).collect();
    if body.trim().is_empty() {
        return Some(format!("{} 是空文件。", canonical.display()));
    }
    Some(format!("{} 的内容：\n{body}", canonical.display()))
}

fn list_dir(dir: &std::path::Path) -> String {
    let Ok(read) = std::fs::read_dir(dir) else { return "无法列出。".into() };
    let mut names: Vec<String> = read
        .flatten()
        .take(DIR_LIST_LIMIT)
        .map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if e.path().is_dir() { format!("{name}/") } else { name }
        })
        .collect();
    names.sort();
    if names.is_empty() { "（空）".into() } else { names.join("、") }
}

const FILE_WRITE_LIMIT: usize = 1_000_000;

/// 把用户输入的路径解析到白名单目录内；写文件时允许目标尚不存在。
fn resolve_under_roots(path: &str, must_exist: bool) -> Result<std::path::PathBuf, String> {
    let raw = path.trim();
    if raw.is_empty() {
        return Err("路径不能为空".into());
    }
    let roots = fs_roots();
    if roots.is_empty() {
        return Err("请先在「本地控制」里配置允许访问的目录".into());
    }
    let requested = std::path::PathBuf::from(raw);
    if escapes(&requested) {
        return Err("出于安全考虑，不能访问上级目录".into());
    }
    if requested.is_absolute() {
        if must_exist || requested.exists() {
            let canonical = std::fs::canonicalize(&requested).map_err(|_| "路径不存在".to_string())?;
            if !roots.iter().any(|root| canonical.starts_with(root)) {
                return Err("这个路径不在允许访问的目录内".into());
            }
            return Ok(canonical);
        }
        let parent = requested.parent().ok_or("路径无效")?;
        let parent = std::fs::canonicalize(parent).map_err(|_| "上级目录不存在".to_string())?;
        if !roots.iter().any(|root| parent.starts_with(root)) {
            return Err("这个路径不在允许访问的目录内".into());
        }
        return Ok(parent.join(requested.file_name().ok_or("路径无效")?));
    }
    if must_exist {
        for root in &roots {
            let candidate = root.join(&requested);
            if candidate.exists() {
                let canonical = std::fs::canonicalize(&candidate).map_err(|_| "路径不存在".to_string())?;
                if roots.iter().any(|r| canonical.starts_with(r)) {
                    return Ok(canonical);
                }
            }
        }
        return Err("没有找到这个文件或目录".into());
    }
    let root = roots.first().ok_or("未配置目录")?;
    let candidate = root.join(&requested);
    if let Some(parent) = candidate.parent() {
        if !parent.is_dir() {
            return Err("上级目录不存在".into());
        }
    }
    Ok(candidate)
}

pub(crate) fn read_rooted_file(path: &str) -> Result<String, String> {
    let canonical = resolve_under_roots(path, true)?;
    if canonical.is_dir() {
        return Err("这是一个目录".into());
    }
    let bytes = std::fs::read(&canonical).map_err(|e| e.to_string())?;
    let body: String = String::from_utf8_lossy(&bytes)
        .chars()
        .take(FILE_READ_LIMIT)
        .collect();
    Ok(body)
}

pub(crate) fn write_rooted_file(path: &str, content: &str) -> Result<String, String> {
    if content.len() > FILE_WRITE_LIMIT {
        return Err("内容超过 1MB 限制".into());
    }
    let target = resolve_under_roots(path, false)?;
    if target.exists() && target.is_dir() {
        return Err("目标是一个目录".into());
    }
    std::fs::write(&target, content.as_bytes()).map_err(|e| e.to_string())?;
    Ok(target.display().to_string())
}

pub(crate) fn open_rooted_path(path: &str) -> Result<(), String> {
    let target = resolve_under_roots(path, true)?;
    open_path(&target)
}

#[cfg(windows)]
fn open_path(path: &std::path::Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let verb: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        return Err("系统无法打开这个路径".into());
    }
    Ok(())
}

#[cfg(not(windows))]
fn open_path(path: &std::path::Path) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Read-only foreground window title as ambient context.
pub(crate) fn screen_context() -> Option<String> {
    let title = crate::foreground::foreground_title();
    let title = title.trim();
    if title.is_empty() {
        Some("暂时读不到前台窗口标题。".into())
    } else {
        Some(format!("当前前台窗口：{title}"))
    }
}

/// Read-only todo recall (model never writes todos).
pub(crate) fn todo_context(text: &str) -> Option<String> {
    if !["待办", "提醒", "todo", "要做的事", "任务清单"].iter().any(|w| text.contains(w)) {
        return None;
    }
    let items = crate::memory::todo_open("local-user");
    if items.is_empty() {
        Some("当前没有未完成的待办。".into())
    } else {
        Some(format!("当前未完成待办：{}", items.join("；")))
    }
}

fn enabled(key: &str) -> bool {
    crate::prefs::get_or(key, "0") == "1"
}

/// Gated weather via wttr.in (no key). Degrades to None on any failure.
pub(crate) fn weather_context(text: &str) -> Option<String> {
    if !enabled("tools.weather") || !text.contains("天气") {
        return None;
    }
    let city = extract_city(text).unwrap_or_else(|| "Beijing".into());
    let url = format!("https://wttr.in/{}?format=%l:+%c+%t+%h&lang=zh", urlencode(&city));
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(6))
        .build();
    let body = agent.get(&url).call().ok()?.into_string().ok()?;
    let line = body.trim();
    if line.is_empty() || line.contains("Unknown") {
        None
    } else {
        Some(format!("天气（wttr.in）：{line}"))
    }
}

/// Gated web search with multiple providers and graceful fallback.
pub(crate) fn search_context(text: &str) -> Option<String> {
    if !enabled("tools.search") {
        return None;
    }
    let q = extract_query(text);
    if q.is_empty() {
        return None;
    }
    if let Some(s) = bing(&q) {
        return Some(format!("网络搜索：{s}"));
    }
    if let Some(s) = ddg_json(&q) {
        return Some(format!("网络搜索：{s}"));
    }
    if let Some(s) = ddg_html(&q) {
        return Some(format!("网络搜索：{s}"));
    }
    Some("搜索暂不可用（网络受限）。".into())
}

/// Headless probe of the primary search provider (ignores the enable gate).
pub(crate) fn probe(q: &str) -> Option<String> {
    bing(q)
}

fn extract_query(text: &str) -> String {
    let mut t = text.to_string();
    for p in ["帮我搜索", "帮我查", "搜索一下", "搜一下", "查一下", "搜一搜", "搜索", "查一查"] {
        t = t.replace(p, "");
    }
    t.trim().trim_matches(|c: char| c.is_ascii_punctuation()).chars().take(60).collect()
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(6))
        .build()
}

fn get(url: &str) -> Option<String> {
    agent()
        .get(url)
        .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) zhimo/1.0")
        .call()
        .ok()?
        .into_string()
        .ok()
}

fn strip_html(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&nbsp;", " ").trim().to_string()
}

fn ddg_json(q: &str) -> Option<String> {
    let body = get(&format!("https://api.duckduckgo.com/?q={}&format=json&no_html=1", urlencode(q)))?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    let abstract_text = v.get("AbstractText").and_then(|x| x.as_str()).unwrap_or("");
    if !abstract_text.is_empty() {
        return Some(abstract_text.chars().take(200).collect());
    }
    let topic = v.get("RelatedTopics")?.as_array()?.iter().find_map(|t| {
        t.get("Text").and_then(|x| x.as_str()).map(String::from)
    })?;
    if topic.is_empty() { None } else { Some(topic.chars().take(200).collect()) }
}

fn ddg_html(q: &str) -> Option<String> {
    let html = get(&format!("https://html.duckduckgo.com/html/?q={}", urlencode(q)))?;
    let snippet = html.split("result__snippet").nth(1)?;
    let text = strip_html(snippet.split('>').nth(1)?.split("</a>").next().unwrap_or(""));
    if text.is_empty() { None } else { Some(text.chars().take(200).collect()) }
}

fn is_content_url(url: &str) -> bool {
    if !url.starts_with("http") {
        return false;
    }
    let lower = url.to_lowercase();
    if lower.contains("bing.net") {
        return false;
    }
    const STATIC_EXT: &[&str] = &[
        ".css", ".js", ".png", ".jpg", ".jpeg", ".gif", ".svg", ".ico", ".webp",
        ".woff", ".woff2", ".ttf",
    ];
    !STATIC_EXT.iter().any(|ext| lower.contains(ext))
}

fn bing(q: &str) -> Option<String> {
    let html = get(&format!("https://www.bing.com/search?q={}", urlencode(q)))?;
    let algo = html.split("b_algo").nth(1)?;
    // 结果块里可能先出现样式/脚本/CDN 链接，取第一个真实内容链接。
    let url = algo
        .split("href=\"")
        .skip(1)
        .filter_map(|part| part.split('"').next())
        .find(|candidate| is_content_url(candidate))
        .unwrap_or("")
        .to_string();
    let p = algo.split("<p").nth(1)?;
    let text = strip_html(p.split('>').nth(1)?.split("</p>").next().unwrap_or(""));
    if text.is_empty() {
        return None;
    }
    let snippet: String = text.chars().take(200).collect();
    if !url.is_empty() {
        Some(format!("{snippet}\n来源：{url}"))
    } else {
        Some(snippet)
    }
}

fn extract_city(text: &str) -> Option<String> {
    // "北京天气" / "天气 上海" / "上海天气怎么样"
    let t = text.replace("天气", "").replace("怎么样", "").replace("今天", "").replace("现在", "");
    let t = t.trim().trim_matches(|c: char| c.is_ascii_punctuation() || c == '的');
    if t.is_empty() { None } else { Some(t.chars().take(12).collect()) }
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::is_content_url;

    #[test]
    fn filters_bing_static_assets() {
        assert!(!is_content_url(
            "https://s2.tc.bing.net/rp/vlzlb9l5G2c23fVqamzc_M4u4oI.gz.css"
        ));
        assert!(!is_content_url("https://www.bing.com/rp/logo.png"));
        assert!(is_content_url("https://example.com/article"));
        assert!(is_content_url("https://www.bing.com/ck/a?u=a1abc"));
    }
}
