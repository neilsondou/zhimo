#[repr(C)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[repr(C)]
struct MemoryStatusEx {
    length: u32,
    memory_load: u32,
    total_phys: u64,
    avail_phys: u64,
    total_page_file: u64,
    avail_page_file: u64,
    total_virtual: u64,
    avail_virtual: u64,
    avail_extended_virtual: u64,
}

#[repr(C)]
struct SystemPowerStatus {
    ac_line_status: u8,
    battery_flag: u8,
    battery_life_percent: u8,
    system_status_flag: u8,
    battery_life_time: u32,
    battery_full_life_time: u32,
}

#[repr(C)]
struct OsVersionInfoW {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform_id: u32,
    service_pack: [u16; 128],
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(value: *mut SystemTime);
    fn GlobalMemoryStatusEx(value: *mut MemoryStatusEx) -> i32;
    fn GetSystemPowerStatus(value: *mut SystemPowerStatus) -> i32;
    fn RtlGetVersion(value: *mut OsVersionInfoW) -> i32;
}

fn local_time() -> SystemTime {
    let mut value = SystemTime {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    unsafe {
        GetLocalTime(&mut value);
    }
    value
}

fn memory_status() -> Option<MemoryStatusEx> {
    let mut value = MemoryStatusEx {
        length: std::mem::size_of::<MemoryStatusEx>() as u32,
        memory_load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page_file: 0,
        avail_page_file: 0,
        total_virtual: 0,
        avail_virtual: 0,
        avail_extended_virtual: 0,
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut value) };
    (ok != 0).then_some(value)
}

fn power_status() -> Option<SystemPowerStatus> {
    let mut value = SystemPowerStatus {
        ac_line_status: 0,
        battery_flag: 0,
        battery_life_percent: 0,
        system_status_flag: 0,
        battery_life_time: 0,
        battery_full_life_time: 0,
    };
    let ok = unsafe { GetSystemPowerStatus(&mut value) };
    (ok != 0).then_some(value)
}

fn os_version() -> Option<(u32, u32, u32)> {
    let mut value = OsVersionInfoW {
        size: std::mem::size_of::<OsVersionInfoW>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform_id: 0,
        service_pack: [0; 128],
    };
    let status = unsafe { RtlGetVersion(&mut value) };
    (status == 0).then_some((value.major, value.minor, value.build))
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - if month <= 2 { 1 } else { 0 };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let shifted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146097 + day_of_era - 719468
}

fn weekday_name(year: i64, month: i64, day: i64) -> &'static str {
    let days = days_from_civil(year, month, day);
    let index = (days + 4).rem_euclid(7) as usize;
    ["日", "一", "二", "三", "四", "五", "六"][index]
}

fn date_time_context(text: &str) -> Option<String> {
    let wants_date = [
        "今天几号",
        "今天是几号",
        "今天几月",
        "今天日期",
        "今天的日期",
        "几月几号",
        "几号",
        "今天是哪天",
    ]
    .iter()
    .any(|word| text.contains(word));
    let wants_weekday = ["星期几", "周几", "礼拜几"].iter().any(|word| text.contains(word));
    let wants_time = [
        "现在几点",
        "几点钟",
        "几点了",
        "今天几点",
        "几点",
        "现在时间",
        "今天时间",
        "今日时间",
        "当前时间",
        "时间",
    ]
    .iter()
    .any(|word| text.contains(word));
    if !wants_date && !wants_weekday && !wants_time {
        return None;
    }
    let time = local_time();
    let date = format!(
        "{}年{}月{}日，星期{}。",
        time.year,
        time.month,
        time.day,
        weekday_name(time.year as i64, time.month as i64, time.day as i64)
    );
    let clock = format!("{:02}:{:02}。", time.hour, time.minute);
    match (wants_date || wants_weekday, wants_time) {
        (true, true) => Some(format!("今天是{date}现在是{clock}")),
        (true, false) => Some(format!("今天是{date}")),
        (false, true) => Some(format!("现在是{clock}")),
        (false, false) => None,
    }
}

fn system_context(text: &str) -> Option<String> {
    let wants_system = [
        "系统信息",
        "电脑信息",
        "电脑配置",
        "什么系统",
        "操作系统",
        "系统版本",
        "cpu",
        "处理器",
        "几核",
        "内存",
    ]
    .iter()
    .any(|word| text.to_lowercase().contains(word));
    if !wants_system {
        return None;
    }
    let threads = std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(0);
    let computer = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "未知电脑".into());
    let mut parts = vec![format!("操作系统：Windows。电脑名：{computer}。CPU 逻辑核心：{threads}。")];
    if let Some((major, minor, build)) = os_version() {
        parts.push(format!("Windows 版本：{major}.{minor}（构建 {build}）。"));
    }
    if let Some(memory) = memory_status() {
        let total_gb = memory.total_phys as f64 / 1024.0 / 1024.0 / 1024.0;
        let available_gb = memory.avail_phys as f64 / 1024.0 / 1024.0 / 1024.0;
        parts.push(format!(
            "物理内存：{total_gb:.1} GB，可用 {available_gb:.1} GB，占用 {}%。",
            memory.memory_load
        ));
    }
    Some(parts.join(""))
}

fn battery_context(text: &str) -> Option<String> {
    if !text.contains("电量") && !text.contains("电池") {
        return None;
    }
    let status = power_status()?;
    if status.battery_life_percent == 255 {
        return Some("未检测到电池。".into());
    }
    let power = if status.ac_line_status == 1 { "已接通电源" } else { "使用电池" };
    Some(format!("电池电量：{}%。{power}。", status.battery_life_percent))
}

fn model_context(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    if ![
        "模型加载",
        "模型状态",
        "有哪些模型",
        "什么模型",
        "tiny",
        "medium",
    ]
    .iter()
    .any(|word| lower.contains(word))
    {
        return None;
    }
    let tiny = crate::find_model("zhimo-tiny.gguf");
    let tiny_state = match tiny {
        Some(path) if crate::is_loaded(&path) => "已加载",
        Some(_) => "已就位，尚未加载",
        None => "未找到",
    };
    let online_state = if crate::online::configured() {
        format!("已配置（{}）", crate::online::model())
    } else {
        "未配置".to_string()
    };
    Some(format!(
        "zhimo-tiny：{tiny_state}。在线顾问模型：{online_state}。"
    ))
}

pub fn context(text: &str) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(value) = date_time_context(text) {
        parts.push(value);
    }
    if let Some(value) = system_context(text) {
        parts.push(value);
    }
    if let Some(value) = battery_context(text) {
        parts.push(value);
    }
    if let Some(value) = model_context(text) {
        parts.push(value);
    }
    if let Some(value) = crate::tools_ext::todo_context(text) {
        parts.push(value);
    }
    if let Some(value) = crate::tools_ext::weather_context(text) {
        parts.push(value);
    }
    if let Some(value) = crate::tools_ext::search_context(text) {
        parts.push(value);
    }
    (!parts.is_empty()).then(|| parts.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::{context, weekday_name};

    #[test]
    fn detects_local_date_and_time_questions() {
        assert!(context("今天是几号").is_some());
        assert!(context("现在几点").is_some());
        assert!(context("今天几点").is_some());
        assert!(context("今天星期几").is_some());
        assert!(context("你好").is_none());
    }

    #[test]
    fn detects_system_battery_and_model_questions() {
        assert!(context("看看电脑配置和内存").is_some());
        assert!(context("现在电量多少").is_some());
        assert!(context("模型加载了吗").is_some());
    }

    #[test]
    fn computes_weekday_from_civil_date() {
        assert_eq!(weekday_name(2026, 11, 29), "日");
        assert_eq!(weekday_name(2026, 11, 30), "一");
    }
}
