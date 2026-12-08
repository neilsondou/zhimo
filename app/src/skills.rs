//! Skill registry: named, describable capabilities the agent / chat auto-invoke
//! from vague user questions. Matching = keywords first, then embedding similarity
//! (bge) so natural phrasing still triggers the right skill.

pub(crate) struct Skill {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub keywords: &'static [&'static str],
}

pub(crate) const SKILLS: &[Skill] = &[
    Skill { id: "time", name: "时间", desc: "查询现在几点、当前时间、啥时候了", keywords: &["几点", "时间", "钟点", "什么时候", "啥时候", "何时", "现在几点"] },
    Skill { id: "date", name: "日期", desc: "查询今天几号、几月几号、日期", keywords: &["几号", "几月", "日期", "今天哪天", "多少号"] },
    Skill { id: "weekday", name: "星期", desc: "查询今天星期几、周几", keywords: &["星期", "周几", "礼拜", "周末"] },
    Skill { id: "system", name: "系统信息", desc: "电脑配置、内存、CPU、系统版本", keywords: &["配置", "内存", "电脑", "系统版本", "cpu", "硬件"] },
    Skill { id: "battery", name: "电池", desc: "电量百分比、是否充电", keywords: &["电量", "电池", "充电", "剩多少电"] },
    Skill { id: "alarm", name: "闹钟", desc: "设置闹钟、定时提醒、几点叫我、查看已有闹钟", keywords: &["闹钟", "定时", "叫我", "提醒我", "几点提醒"] },
    Skill { id: "file", name: "文件", desc: "读取或列出白名单目录中的本机文件", keywords: &["文件", "目录", "文件夹", "读取", "列出"] },
    Skill { id: "screen", name: "屏幕", desc: "当前前台窗口标题、我正在用什么软件", keywords: &["屏幕", "窗口", "前台", "当前应用", "正在用"] },
    Skill { id: "todos", name: "待办", desc: "查看未完成的待办、提醒、任务清单", keywords: &["待办", "提醒", "任务", "要做", "清单"] },
    Skill { id: "memory_search", name: "记忆检索", desc: "回忆我之前说过、喜欢、告诉你的事、我的名字", keywords: &["我之前", "我说过", "还记得", "记得", "过去说", "我叫什么", "我喜欢什么", "告诉过你", "我的名字"] },
    Skill { id: "weather", name: "天气", desc: "查询天气、气温、是否下雨（需在线）", keywords: &["天气", "下雨", "气温", "温度多少", "冷不冷"] },
    Skill { id: "search", name: "网络搜索", desc: "联网搜索、查一下、搜一下资料", keywords: &["搜索", "搜一下", "查一下", "搜一搜", "帮我查"] },
    Skill { id: "unit", name: "单位换算", desc: "公里英里、公斤磅、摄氏华氏换算", keywords: &["换算", "英里", "磅", "华氏", "摄氏", "公里等于"] },
    Skill { id: "calc", name: "计算", desc: "算术计算、加减乘除、等于多少", keywords: &["等于多少", "计算", "算一下", "加", "减", "乘", "除", "多少钱"] },
    Skill { id: "model", name: "模型状态", desc: "本地或在线模型是否加载、就位", keywords: &["模型", "加载了吗", "就位"] },
    Skill { id: "dice", name: "掷骰子", desc: "掷骰子、随机数、随机选一个", keywords: &["骰子", "随机数", "随机", "掷一个"] },
    Skill { id: "coin", name: "抛硬币", desc: "抛硬币、正面反面、二选一", keywords: &["硬币", "正面", "反面", "抛一个"] },
    Skill { id: "joke", name: "笑话", desc: "讲个笑话、逗我开心、来点有趣的", keywords: &["笑话", "逗我", "有趣", "开心一下", "讲个"] },
];

/// Fuzzy match: keywords first, then embedding cosine similarity.
pub(crate) fn detect(text: &str) -> Option<&'static Skill> {
    let lower = text.to_lowercase();
    // Age / identity questions are for the model, not the clock.
    if ["岁", "年龄", "多大", "几岁", "你是谁", "你叫什么"].iter().any(|w| text.contains(w)) {
        return None;
    }
    // “你是什么模型”是身份问题，不该被“模型状态”技能抢答。
    if ["你是什么模型", "你用的什么模型", "你什么模型", "你底层是什么", "你的底座是什么", "你是什么"]
        .iter()
        .any(|w| text.contains(w))
    {
        return None;
    }
    // “模型加载了吗”会被计算技能的“加”字误抢，先明确路由到模型状态。
    if text.contains("模型") && (text.contains("加载") || text.contains("就位") || text.contains("状态")) {
        return SKILLS.iter().find(|s| s.id == "model");
    }
    // 能力问题（能不能看屏幕/控制电脑）交给模型明确拒绝，别当系统查询。
    if (text.contains("你能") || text.contains("你会") || text.contains("可以"))
        && (text.contains("屏幕") || text.contains("控制") || text.contains("看到我") || text.contains("读我"))
    {
        return None;
    }
    if let Some(s) = SKILLS.iter().find(|s| s.keywords.iter().any(|k| lower.contains(k))) {
        return Some(s);
    }
    // 数量/事实类问题交给模型，别被日期、系统等技能误匹配。
    if ["多少", "多高", "多长", "多远", "多重", "几天", "几个", "哪年", "哪国", "是谁"]
        .iter()
        .any(|w| text.contains(w))
    {
        return None;
    }
    // Embedding fallback for natural phrasing without exact keywords.
    // Skip greetings / very short chit-chat to avoid false positives.
    const GREETINGS: [&str; 8] = ["你好", "您好", "嗨", "在吗", "谢谢", "感谢", "早安", "晚安"];
    if text.chars().count() < 4 || GREETINGS.iter().any(|g| text.contains(g)) {
        return None;
    }
    let Ok(q) = crate::embed::embed(text) else { return None };
    let descs = desc_embeddings();
    let mut best: Option<(&'static Skill, f32)> = None;
    for (s, d) in SKILLS.iter().zip(descs) {
        let sim = cosine(&q, d);
        if sim > 0.5 && best.map(|(_, b)| sim > b).unwrap_or(true) {
            best = Some((s, sim));
        }
    }
    best.map(|(s, _)| s)
}

fn desc_embeddings() -> &'static Vec<Vec<f32>> {
    static CACHE: std::sync::OnceLock<Vec<Vec<f32>>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        SKILLS
            .iter()
            .map(|s| crate::embed::embed(s.desc).unwrap_or_default())
            .collect()
    })
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    dot // embeddings are L2-normalized
}

/// Execute a skill, returning an observation string.
pub(crate) fn run(id: &str, text: &str, online: bool) -> Option<String> {
    match id {
        "time" => crate::local_tools::context("现在几点"),
        "date" => crate::local_tools::context("今天几号"),
        "weekday" => crate::local_tools::context("今天星期几"),
        "system" => crate::local_tools::context("电脑配置和内存"),
        "battery" => crate::local_tools::context("现在电量多少"),
        "model" => crate::local_tools::context("模型加载了吗"),
        "alarm" => {
            let items = crate::alarm::list();
            if items.is_empty() {
                Some("现在没有闹钟；在工作台的闹钟面板里可以添加定时提醒。".into())
            } else {
                let lines: Vec<String> = items
                    .iter()
                    .map(|item| {
                        let label = item.get("label").and_then(|v| v.as_str()).unwrap_or("");
                        let at = item.get("at_ms").and_then(|v| v.as_i64()).unwrap_or(0);
                        let remain_ms = at.saturating_sub(crate::now_ms());
                        let when = if remain_ms <= 0 {
                            "即将".to_string()
                        } else {
                            format!("约{}分钟后", (remain_ms + 59_999) / 60_000)
                        };
                        format!("{label}（{when}）")
                    })
                    .collect();
                Some(format!("当前闹钟：{}", lines.join("；")))
            }
        }
        "file" => crate::tools_ext::file_context(text),
        "screen" => crate::tools_ext::screen_context(),
        "todos" => crate::tools_ext::todo_context(text),
        "memory_search" => {
            let hits = crate::memory::search_notes("local-user", text);
            Some(if hits.is_empty() { "没有相关记忆".into() } else { hits.join("；") })
        }
        "weather" => {
            if !online { return Some("离线，无法查天气".into()); }
            crate::tools_ext::weather_context(text)
        }
        "search" => {
            if !online { return Some("离线，无法搜索".into()); }
            crate::tools_ext::search_context(text)
        }
        "calc" => calc(text),
        "dice" => {
            let sides = extract_num(text).unwrap_or(6).clamp(2, 100);
            let roll = (crate::now_ms() % sides as i64) + 1;
            Some(format!("掷骰子（{sides}面）：{roll}"))
        }
        "coin" => {
            Some(if crate::now_ms() % 2 == 0 { "抛硬币：正面" } else { "抛硬币：反面" }.into())
        }
        "joke" => {
            const JOKES: [&str; 4] = [
                "为什么程序员喜欢黑暗？因为光会产生 bug。",
                "我问电脑冷不冷，它说它有很多窗口（Windows）。",
                "别担心，凡事都有第一次——除了第二次。",
                "我的余额和我的心情一样，都是负的。",
            ];
            Some(JOKES[(crate::now_ms() / 1000 % 4) as usize].into())
        }
        "unit" => unit(text),
        _ => None,
    }
}

fn extract_num(text: &str) -> Option<u32> {
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn unit(text: &str) -> Option<String> {
    let n = extract_num(text)? as f64;
    if text.contains("英里") { Some(format!("{n} 公里 ≈ {:.2} 英里", n * 0.621371)) }
    else if text.contains("磅") { Some(format!("{n} 公斤 ≈ {:.2} 磅", n * 2.20462)) }
    else if text.contains("华氏") { Some(format!("{n} 摄氏 ≈ {:.1} 华氏", n * 9.0 / 5.0 + 32.0)) }
    else if text.contains("摄氏") { Some(format!("{n} 华氏 ≈ {:.1} 摄氏", (n - 32.0) * 5.0 / 9.0)) }
    else { None }
}

/// Tiny safe arithmetic evaluator: numbers + - * / ( ) and spaces.
pub(crate) fn calc(text: &str) -> Option<String> {
    let normalized = text
        .replace("乘以", "*")
        .replace("乘", "*")
        .replace("加上", "+")
        .replace("加", "+")
        .replace("减去", "-")
        .replace("减", "-")
        .replace("除以", "/")
        .replace("除", "/")
        .replace('×', "*")
        .replace('÷', "/")
        .replace('（', "(")
        .replace('）', ")");
    let expr: String = normalized
        .chars()
        .filter(|c| c.is_ascii_digit() || "+-*/(). ".contains(*c))
        .collect();
    let expr = expr.trim();
    if expr.is_empty() || !expr.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut p = Parser { s: expr.as_bytes(), i: 0 };
    let v = p.expr()?;
    if p.i != p.s.len() || !v.is_finite() {
        return None;
    }
    Some(format!("{expr} = {v:.4}").trim_end_matches('0').trim_end_matches('.').to_string())
}

struct Parser<'a> { s: &'a [u8], i: usize }
impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> { self.s.get(self.i).copied() }
    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        while let Some(c) = self.peek() {
            if c == b'+' { self.i += 1; v += self.term()?; }
            else if c == b'-' { self.i += 1; v -= self.term()?; }
            else { break; }
        }
        Some(v)
    }
    fn term(&mut self) -> Option<f64> {
        let mut v = self.factor()?;
        while let Some(c) = self.peek() {
            if c == b'*' { self.i += 1; v *= self.factor()?; }
            else if c == b'/' { self.i += 1; let d = self.factor()?; if d == 0.0 { return None; } v /= d; }
            else { break; }
        }
        Some(v)
    }
    fn factor(&mut self) -> Option<f64> {
        while self.peek() == Some(b' ') { self.i += 1; }
        match self.peek()? {
            b'(' => { self.i += 1; let v = self.expr()?; if self.peek() != Some(b')') { return None; } self.i += 1; Some(v) }
            b'-' => { self.i += 1; Some(-self.factor()?) }
            c if c.is_ascii_digit() || c == b'.' => {
                let start = self.i;
                while matches!(self.peek(), Some(c) if c.is_ascii_digit() || c == b'.') { self.i += 1; }
                std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{detect, calc, unit};

    #[test]
    fn vague_question_matches_time() {
        assert_eq!(detect("几点了").map(|s| s.id), Some("time"));
        assert_eq!(detect("现在几点").map(|s| s.id), Some("time"));
        assert_eq!(detect("今天星期几").map(|s| s.id), Some("weekday"));
        assert_eq!(detect("掷个骰子").map(|s| s.id), Some("dice"));
        assert_eq!(detect("讲个笑话").map(|s| s.id), Some("joke"));
    }

    #[test]
    fn calculator_evaluates() {
        assert_eq!(calc("1+2*3").as_deref(), Some("1+2*3 = 7"));
        assert_eq!(calc("(1+2)*3").as_deref(), Some("(1+2)*3 = 9"));
        assert_eq!(calc("8乘12等于几").as_deref(), Some("8*12 = 96"));
        assert_eq!(calc("63加37等于多少").as_deref(), Some("63+37 = 100"));
        assert!(calc("1/0").is_none());
    }

    #[test]
    fn identity_model_question_does_not_hit_model_status() {
        assert_eq!(detect("你是什么模型").map(|s| s.id), None);
        assert_eq!(detect("你用的什么模型").map(|s| s.id), None);
        assert_eq!(detect("模型加载了吗").map(|s| s.id), Some("model"));
    }

    #[test]
    fn capability_questions_do_not_hit_system_skill() {
        assert_eq!(detect("你会控制我的电脑吗").map(|s| s.id), None);
        assert_eq!(detect("你能读我屏幕上的内容吗").map(|s| s.id), None);
        assert_eq!(detect("你能帮我看看电脑内存吗").map(|s| s.id), Some("system"));
    }

    #[test]
    fn unit_conversion() {
        assert!(unit("10公里等于多少英里").unwrap().contains("6.21"));
        assert!(unit("0摄氏等于多少华氏").unwrap().contains("32"));
    }
}
