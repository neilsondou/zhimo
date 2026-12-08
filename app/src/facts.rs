#[derive(Clone, Debug)]
pub struct FactContext {
    pub content: &'static str,
    pub source: &'static str,
}

const FACTS: &[(&[&str], &str, &str)] = &[
    (
        &["珠穆朗玛", "珠峰", "everest", "喜马拉雅山多高", "喜马拉雅山最高", "喜马拉雅山的高度"],
        "喜马拉雅山脉最高峰珠穆朗玛峰的最新官方高程为8848.86米。",
        "2020年中尼联合公布",
    ),
    (
        &["真空光速", "光速是多少", "光的速度"],
        "真空中的光速为299,792,458米/秒，是一个精确的物理常数。",
        "国际单位制定义",
    ),
    (
        &["标准大气压", "水沸点", "水什么时候沸腾", "水多少度沸腾", "多少度沸腾"],
        "在标准大气压（101.325千帕）下，纯水的沸点为100摄氏度；气压变化时沸点会变化。",
        "标准大气压定义",
    ),
    (
        &["长城有多长", "长城总长", "万里长城", "长城长度", "长城多长"],
        "中国历代长城总长度超过2.1万公里，其中明长城约8851.8公里。",
        "国家文物局长城认定数据",
    ),
    (
        &["省级行政区", "多少个省级", "多少个省", "省份数量"],
        "中国共有34个省级行政区，包括23个省、5个自治区、4个直辖市和2个特别行政区。",
        "中国行政区划",
    ),
    (
        &["闰年二月", "闰年2月", "闰年的2月"],
        "闰年的2月有29天。",
        "公历规则",
    ),
    (
        &["闰年"],
        "闰年全年共有366天。",
        "公历规则",
    ),
    (
        &["平年二月", "平年2月", "平年的2月"],
        "平年的2月有28天。",
        "公历规则",
    ),
    (
        &["平年"],
        "平年全年共有365天。",
        "公历规则",
    ),
    (
        &["天然卫星", "地球卫星"],
        "地球唯一的天然卫星是月球。",
        "天文学常识",
    ),
    (
        &["水由什么元素", "水是什么组成", "水的组成", "水由哪两种元素"],
        "水由氢元素和氧元素组成，化学式为H₂O。",
        "化学常识",
    ),
    (
        &["太阳系有几颗", "太阳系多少颗行星", "太阳系有几大行星"],
        "太阳系有八颗行星，按离太阳由近到远依次为水星、金星、地球、火星、木星、土星、天王星和海王星。",
        "天文学常识",
    ),
];

pub fn context(text: &str) -> Option<FactContext> {
    let lower = text.to_lowercase();
    FACTS
        .iter()
        .find(|(keywords, _, _)| keywords.iter().any(|keyword| lower.contains(keyword)))
        .map(|(_, content, source)| FactContext { content, source })
}

pub fn prompt(text: &str) -> Option<String> {
    context(text).map(|fact| {
        format!(
            "本地事实资料（必须优先据此回答，不要改成其他精确数值）：{}\n来源：{}",
            fact.content, fact.source
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_everest_with_official_height() {
        let value = context("喜马拉雅山多高").unwrap();
        assert!(value.content.contains("8848.86"));
        assert!(value.source.contains("2020"));
    }

    #[test]
    fn matches_verified_common_facts() {
        assert!(context("闰年全年几天").unwrap().content.contains("366"));
        assert!(context("中国有多少省级行政区").unwrap().content.contains("34"));
        assert!(context("水是什么组成的").unwrap().content.contains("H₂O"));
    }

    #[test]
    fn unrelated_questions_do_not_match() {
        assert!(context("你好").is_none());
        assert!(context("帮我写周报").is_none());
    }
}
