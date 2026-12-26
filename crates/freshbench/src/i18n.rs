//! Every user-visible string of the generated site (report pages and the
//! sample section) in English, Korean and Simplified Chinese, in one place.
//!
//! A string is a [`Text`] constant: a missing key is a compile error, and a
//! missing translation cannot be left out of the struct either. The tests
//! below fail on an empty translation, on a placeholder (`{0}`) one language
//! has and another lacks, and on markup (tags, links, `<code>` spans) that is
//! not the same in all three languages, so a translation cannot drop a link or
//! a number. There is no fallback: every page is rendered from the language's
//! own column.
//!
//! What is never translated: tool names, metric ids (`ged`, `joern_ged`,
//! `types`, `recompile`, `strict`), the Union/Intersection metric names,
//! status ids, scorer ids, code, and the content of table data cells. Data
//! cells (`<td>`) are byte-identical in every language, so the short notation
//! inside them (`med`, `at 0`, `separated`, ...) stays in English and the
//! pages explain it ([`report::NOTATION`]). Values from `--meta` (title,
//! corpus, notes) and from the run (reasons, policy notes) are data and are
//! printed as given.
//!
//! URL scheme: English is the site root, as it always was; Korean and Chinese
//! mirror it under `ko/` and `zh/` (`/dedup/index.html` is `/ko/dedup/index.html`
//! in Korean). Links between pages of one language are therefore the same
//! relative links in every language; only links to the shared data files
//! (`summary.json`, `results.json`, ...), which exist once, and the language
//! switcher depend on the page's place ([`Place`]).

/// A language of the site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lang {
    En,
    Ko,
    Zh,
}

impl Lang {
    /// English first: the default, at the site root.
    pub const ALL: [Lang; 3] = [Lang::En, Lang::Ko, Lang::Zh];

    /// The directory a language's mirror lives in (none for English).
    pub fn dir(self) -> &'static str {
        match self {
            Lang::En => "",
            Lang::Ko => "ko",
            Lang::Zh => "zh",
        }
    }

    /// BCP 47 tag for `lang` and `hreflang`.
    pub fn tag(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ko => "ko",
            Lang::Zh => "zh-Hans",
        }
    }

    /// The language's own name, as the switcher shows it.
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Ko => "한국어",
            Lang::Zh => "简体中文",
        }
    }
}

/// One user-visible string in every language. `{0}`, `{1}`, ... are filled by
/// [`Text::fill`] with HTML the caller has already escaped.
#[derive(Clone, Copy, Debug)]
pub struct Text {
    pub key: &'static str,
    pub en: &'static str,
    pub ko: &'static str,
    pub zh: &'static str,
}

impl Text {
    pub fn get(&self, l: Lang) -> &'static str {
        match l {
            Lang::En => self.en,
            Lang::Ko => self.ko,
            Lang::Zh => self.zh,
        }
    }

    /// The string with `{n}` replaced by `args[n]`. A brace that is not a
    /// placeholder of an argument given is kept as it is.
    pub fn fill(&self, l: Lang, args: &[&str]) -> String {
        let mut out = String::new();
        let mut rest = self.get(l);
        while let Some(i) = rest.find('{') {
            out.push_str(&rest[..i]);
            let tail = &rest[i..];
            let arg = tail.find('}').and_then(|c| {
                tail[1..c]
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n < args.len())
                    .map(|n| (c, n))
            });
            match arg {
                Some((c, n)) => {
                    out.push_str(args[n]);
                    rest = &tail[c + 1..];
                }
                None => {
                    out.push('{');
                    rest = &tail[1..];
                }
            }
        }
        out.push_str(rest);
        out
    }
}

/// Where a page is: its language, the directory of its English version
/// relative to the site root (`""`, `"dedup"`, `"sample"`), and whether the
/// other languages were generated (only then is there a switcher to them).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub lang: Lang,
    pub dir: String,
    pub localized: bool,
}

impl Place {
    /// A single English page with no translations next to it.
    pub fn english() -> Place {
        Place {
            lang: Lang::En,
            dir: String::new(),
            localized: false,
        }
    }

    /// A page of a site generated in every language.
    pub fn new(lang: Lang, dir: &str) -> Place {
        Place {
            lang,
            dir: dir.trim_matches('/').to_string(),
            localized: true,
        }
    }

    /// `../` up to the site root.
    fn up(&self) -> String {
        let depth = self.dir.split('/').filter(|c| !c.is_empty()).count()
            + usize::from(self.lang != Lang::En);
        "../".repeat(depth)
    }

    /// The relative link from this page to `file` of the same directory in
    /// language `to`.
    pub fn href(&self, to: Lang, file: &str) -> String {
        let mut h = self.up();
        if to != Lang::En {
            h.push_str(to.dir());
            h.push('/');
        }
        if !self.dir.is_empty() {
            h.push_str(&self.dir);
            h.push('/');
        }
        h.push_str(file);
        h
    }

    /// A shared data file of this directory (`summary.json`): it exists once,
    /// next to the English page.
    pub fn data(&self, file: &str) -> String {
        if self.lang == Lang::En {
            file.to_string()
        } else {
            self.href(Lang::En, file)
        }
    }

    /// The language switcher of page `file`, or nothing for a page with no
    /// translations.
    pub fn switcher(&self, file: &str) -> String {
        if !self.localized {
            return String::new();
        }
        let mut s = format!(
            "<nav class=lang-switch aria-label=\"{}\">",
            common::LANGUAGE.get(self.lang)
        );
        for l in Lang::ALL {
            s.push_str(&format!(
                "<a href=\"{}\" hreflang={t} lang={t}{}>{}</a>",
                self.href(l, file),
                if l == self.lang {
                    " aria-current=page"
                } else {
                    ""
                },
                l.name(),
                t = l.tag(),
            ));
        }
        s + "</nav>"
    }

    /// `<link rel=alternate>` for every language of page `file`.
    pub fn alternates(&self, file: &str) -> String {
        if !self.localized {
            return String::new();
        }
        let mut s = String::new();
        for l in Lang::ALL {
            s.push_str(&format!(
                "<link rel=alternate hreflang={} href=\"{}\">",
                l.tag(),
                self.href(l, file)
            ));
        }
        s + &format!(
            "<link rel=alternate hreflang=x-default href=\"{}\">",
            self.href(Lang::En, file)
        )
    }
}

macro_rules! texts {
    ($($name:ident: $en:expr, $ko:expr, $zh:expr;)*) => {
        $(pub const $name: Text = Text { key: stringify!($name), en: $en, ko: $ko, zh: $zh };)*
        /// Every string of this group, for the tests.
        pub const ALL: &[Text] = &[$($name),*];
    };
}

/// Chrome shared by every page.
pub mod common {
    use super::Text;
    texts! {
        LANGUAGE: "Language", "언어", "语言";
        PRIMARY: "Primary", "주 메뉴", "主导航";
        LEADERBOARD: "Leaderboard", "리더보드", "排行榜";
        CORPUS: "Corpus", "코퍼스", "语料库";
        THEME: "Theme", "테마", "主题";
        LIGHT_MODE: "Light mode", "라이트 모드", "浅色模式";
        DARK_MODE: "Dark mode", "다크 모드", "深色模式";
        METRIC_TABLE: "Metric table", "지표 표", "指标表";
        PROVENANCE: "Provenance", "출처 정보", "溯源信息";
        // the page that explains the tables, and the summary to copy
        SEE_ABOUT: "About this table", "이 표 설명", "关于此表";
        PAGE_ABOUT: "About the tables", "표 설명", "表格说明";
        PAGE_SUMMARY: "Summary to copy", "복사용 요약", "可复制的摘要";
        ABOUT_INTRO:
            "What the tables of the page measure and how to read them, section by section. The numbers are on the page itself.",
            "페이지의 표가 무엇을 측정하고 어떻게 읽는지 섹션별로 설명합니다. 수치는 페이지 자체에 있습니다.",
            "按章节说明页面上各表衡量什么以及如何阅读。数字在页面本身。";
        ABOUT_GENERAL: "Overview", "개요", "概述";
        BACK_TO_TABLE: "Back to the table", "표로 돌아가기", "返回表格";
        SUMMARY_INTRO:
            "The ranking as plain Markdown, to paste into an issue, a chat or a document. Every number is the page's.",
            "순위를 이슈, 채팅, 문서에 바로 붙여 넣을 수 있는 Markdown 텍스트로 제공합니다. 수치는 모두 페이지와 같습니다.",
            "以纯 Markdown 文本提供排名，可直接粘贴到 issue、聊天或文档中。所有数字均与页面一致。";
        COPY: "Copy", "복사", "复制";
        COPIED: "Copied", "복사됨", "已复制";
        SUMMARY_RAW: "Plain text file", "텍스트 파일", "纯文本文件";
        SUM_RANK: "rank", "순위", "排名";
        SUM_TOOL: "tool", "도구", "工具";
        SUM_GED: "mean GED", "평균 GED", "平均 GED";
        SUM_SCORED: "scored rows", "채점 행", "已评分行";
        SUM_RANK_COMMON: "rank on common rows", "공통 행 순위", "共同行排名";
        SUM_GED_COMMON: "mean GED on common rows", "공통 행 평균 GED", "共同行平均 GED";
        SUM_PERFECT: "perfect", "완전 일치", "完全一致";
        SUMMARY_OVERLAP:
            "Ranked by mean GED over the rows each tool scored (lower is better); a range is an approximate distance's lower and upper bound. ≈: the tool's range overlaps a neighbour's, so the two could be ordered the other way.",
            "각 도구가 채점한 행의 평균 GED 순입니다(낮을수록 좋음). 범위는 근사 거리의 하한과 상한입니다. ≈: 이웃 도구와 범위가 겹쳐 순서가 바뀔 수 있습니다.",
            "按各工具已评分行上的平均 GED 排名（越低越好）；区间是近似距离的下界和上界。≈：该工具的区间与相邻工具重叠，二者的顺序可能相反。";
        SUMMARY_COMMON:
            "Common rows: the {0} rows every tool scored, the same functions for every tool.",
            "공통 행: 모든 도구가 채점한 {0}개 행으로, 모든 도구에 같은 함수입니다.",
            "共同行：所有工具都已评分的 {0} 行，对每个工具都是相同的函数。";
        BASIS_GROUP: "Rank by mean GED over", "평균 GED 순위 기준", "平均 GED 排名依据";
        BASIS_SCORED: "the rows each tool scored", "각 도구가 채점한 행", "各工具已评分的行";
        BASIS_COMMON: "the {0} rows every tool scored", "모든 도구가 채점한 {0}개 행", "所有工具都已评分的 {0} 行";
        BASIS_NOTE:
            "On the common rows every tool is compared on the same functions, but only on those every tool scored: \
    they lean towards functions every tool could handle, and they change when a tool is added or removed. \
    The leaderboard's rank is over the rows each tool scored.",
            "공통 행에서는 모든 도구를 같은 함수로 비교하지만, 모든 도구가 채점한 함수만 남습니다. \
    그래서 모든 도구가 처리할 수 있었던 함수 쪽으로 치우치고, 도구가 추가되거나 빠지면 달라집니다. \
    리더보드의 순위는 각 도구가 채점한 행 기준입니다.",
            "在共同行上，所有工具在相同的函数上比较，但只包括每个工具都已评分的函数：\
    它们偏向每个工具都能处理的函数，并且会随工具的增减而变化。\
    排行榜的排名基于各工具已评分的行。";
    }
}

/// The official report: `index.html`, `gaps-<tool>.html` and the uncertainty
/// section (`intervals.rs`).
pub mod report {
    use super::Text;
    texts! {
        METHODOLOGY: "Methodology", "방법론", "方法";
        PROVENANCE_TABLE: "Provenance table", "출처 정보 표", "溯源信息表";
        EYEBROW: "Research benchmark / evaluation results", "연구용 벤치마크 / 평가 결과", "研究基准 / 评测结果";
        DEFAULT_TITLE: "FreshBench results", "FreshBench 결과", "FreshBench 结果";
        METHOD_SUMMARY: "What this measures", "무엇을 측정하는가", "本基准衡量什么";
        METHOD_BODY:
            " Main: the control-flow graph edit distance (GED) between each decompiled function and its source, \
    over the functions a tool scored, next to its coverage (the share of functions it scored), both graphs built by FreshBench's one CFG builder (<code>&amp;&amp;</code>, <code>||</code> and <code>?:</code> are control flow), \
    and whether a tool finds the functions of a stripped binary by itself (function boundaries). \
    Auxiliary: perfect rates on FreshBench's CFG, on Joern's CFG (vendored rust-joern, same GED engine), on types \
    (perfect = arity, every parameter class and every stack-slot local class right against DWARF, from the tool's own evidence; the return class is a signature part, not part of it; locals coverage = local classes matched / DWARF locals with a location) and on recompilation \
    (byte match: the output, compiled as printed with the binary's own compiler, gives the original instructions). \
    <b>Union</b> = perfect on at least one of those (one is enough, so a right signature with a wrong body counts); <b>Intersection</b> = perfect on \
    every one that applies (types where DWARF gives a parameter or stack local to check, recompilation when it was run; a tool that reports no evidence is not perfect there); <b>both CFGs</b> = GED 0 on both graph families; <b>strict</b> = GED 0 from output that parsed without error recovery. \
    A source without control flow matches any output without control flow, an empty body included, so <b>with control flow</b> columns leave those rows out. \
    Recovery: the constants, strings, calls to imported functions (with their argument counts) and member accesses of the source that the output also \
    prints, counted on both sides with the same parser; a GED of 0 says nothing about them. \
    Only maintained decompilers are shown, and no LLM-based ones (the corpus is public). <b>It does not measure correctness</b>: a function can \
    print a wrong constant or argument and still score perfect on the CFG (Recovery shows some of that, not all). Compare tools on the same rows; do not read a score as proof that output is right or wrong.",
            " 주요 지표: 디컴파일된 각 함수와 그 소스 사이의 제어 흐름 그래프 편집 거리(GED)를 도구가 채점한 함수에 대해 구하고, \
    커버리지(도구가 채점한 함수의 비율)와 나란히 보여 줍니다. 두 그래프 모두 FreshBench의 단일 CFG 빌더로 만듭니다(<code>&amp;&amp;</code>, <code>||</code>, <code>?:</code>도 제어 흐름입니다). \
    또한 도구가 스트립된 바이너리에서 함수를 스스로 찾아내는지(함수 경계)를 측정합니다. \
    보조 지표: FreshBench CFG, Joern CFG(벤더링한 rust-joern, 같은 GED 엔진), 타입\
    (완전 일치 = 도구 자신의 증거로 본 인자 개수, 모든 매개변수 클래스, 모든 스택 슬롯 지역 변수 클래스가 DWARF와 일치. 반환 클래스는 시그니처의 일부이며 여기에 포함되지 않음. 지역 변수 커버리지 = 일치한 지역 변수 클래스 / 위치가 있는 DWARF 지역 변수), 재컴파일\
    (바이트 일치: 출력을 출력된 그대로 바이너리 자신의 컴파일러로 컴파일하면 원래 명령어가 나옴) 각각의 완전 일치율입니다. \
    <b>Union</b> = 이 중 하나 이상에서 완전 일치(하나면 충분하므로 시그니처는 맞고 본문은 틀려도 포함됩니다). <b>Intersection</b> = \
    적용되는 모든 항목에서 완전 일치(타입은 DWARF에 확인할 매개변수나 스택 지역 변수가 있을 때, 재컴파일은 실행했을 때 적용. 증거를 보고하지 않는 도구는 그 항목에서 완전 일치가 아닙니다). <b>두 CFG 모두</b> = 두 그래프 계열 모두에서 GED 0. <b>strict</b> = 오류 복구 없이 파싱된 출력에서 GED 0. \
    제어 흐름이 없는 소스는 빈 본문을 포함해 제어 흐름이 없는 어떤 출력과도 일치하므로, <b>제어 흐름 있음</b> 열은 그런 행을 뺍니다. \
    복원(Recovery): 소스의 상수, 문자열, 임포트 함수 호출(인자 개수 포함), 멤버 접근 중 출력에도 나타나는 것을 \
    양쪽 모두 같은 파서로 셉니다. GED가 0이어도 이것들에 대해서는 아무것도 알 수 없습니다. \
    유지보수되는 디컴파일러만 표시하며 LLM 기반 디컴파일러는 표시하지 않습니다(코퍼스가 공개되어 있기 때문입니다). <b>정확성은 측정하지 않습니다</b>: 함수가 \
    잘못된 상수나 인자를 출력해도 CFG에서는 완전 일치로 채점될 수 있습니다(복원 지표가 그중 일부를 보여 주지만 전부는 아닙니다). 도구는 같은 행에서 비교하고, 점수를 출력이 옳거나 틀렸다는 증거로 읽지 마십시오.",
            " 主要指标：每个反编译函数与其源码之间的控制流图编辑距离（GED），在工具已评分的函数上计算，\
    并与其覆盖率（工具已评分函数所占的比例）并列给出；两张图均由 FreshBench 的同一个 CFG 构建器生成（<code>&amp;&amp;</code>、<code>||</code> 和 <code>?:</code> 都算控制流）。\
    此外还衡量工具能否在剥离符号的二进制文件中自行找出函数（函数边界）。\
    辅助指标：FreshBench CFG、Joern CFG（内置的 rust-joern，同一 GED 引擎）、类型\
    （完全一致 = 依据工具自身提供的证据，参数个数、每个参数类别和每个栈槽局部变量类别均与 DWARF 一致；返回类别属于签名的一部分，不计入其中；局部变量覆盖率 = 匹配的局部变量类别数 / 有位置信息的 DWARF 局部变量数）以及重新编译\
    （字节一致：将输出按原样用该二进制文件自身的编译器编译，得到原始指令）上的完全一致率。\
    <b>Union</b> = 至少在其中一项上完全一致（一项即可，因此签名正确而函数体错误也计入）；<b>Intersection</b> = \
    在所有适用项上均完全一致（DWARF 给出可检查的参数或栈局部变量时适用类型项，运行过重新编译时适用重新编译项；未报告证据的工具在该项上不算完全一致）；<b>两种 CFG 均一致</b> = 两种图族上 GED 均为 0；<b>strict</b> = 未经错误恢复即解析成功的输出上 GED 为 0。\
    没有控制流的源码与任何没有控制流的输出（包括空函数体）都匹配，因此<b>含控制流</b>各列排除这些行。\
    还原（Recovery）：源码中的常量、字符串、对导入函数的调用（含参数个数）和成员访问中输出同样打印出来的部分，\
    两侧使用同一解析器计数；GED 为 0 并不说明这些方面的任何情况。\
    只展示仍在维护的反编译器，不包含基于 LLM 的反编译器（语料库是公开的）。<b>本基准不衡量正确性</b>：一个函数\
    即使打印出错误的常量或参数，在 CFG 上仍可能得到完全一致（还原指标能反映其中一部分，但不是全部）。请在相同的行上比较工具；不要把分数当作输出正确或错误的证据。";
        FOOTER:
            "Generated by <code>freshbench report</code> from result rows. Metric families follow \
    <a href=\"https://github.com/Noelo-Lab/decbench\">DecBench</a> (Noelo-Lab); FreshBench uses no DecBench code, so these are not DecBench scores. \
    <a href=\"https://github.com/fission-systems/freshbench\">Source and method</a>.",
            "결과 행으로부터 <code>freshbench report</code>가 생성했습니다. 지표 계열은 \
    <a href=\"https://github.com/Noelo-Lab/decbench\">DecBench</a>(Noelo-Lab)를 따르지만 FreshBench는 DecBench 코드를 전혀 쓰지 않으므로, 이 값은 DecBench 점수가 아닙니다. \
    <a href=\"https://github.com/fission-systems/freshbench\">소스와 방법</a>.",
            "由 <code>freshbench report</code> 根据结果行生成。指标体系沿用 \
    <a href=\"https://github.com/Noelo-Lab/decbench\">DecBench</a>（Noelo-Lab）的设计；FreshBench 未使用任何 DecBench 代码，因此这些不是 DecBench 分数。\
    <a href=\"https://github.com/fission-systems/freshbench\">源码与方法</a>。";
        LANG_NOTE:
            "Language: <code>{0}</code>. The reference graph is defined for this language; \
    compare tools on the rows of this table, not with another language's.",
            "언어: <code>{0}</code>. 기준 그래프는 이 언어에 맞게 정의되어 있으므로, \
    도구는 이 표의 행끼리 비교하고 다른 언어의 표와 비교하지 마십시오.",
            "语言：<code>{0}</code>。参考图是针对该语言定义的；\
    请在本表的行上比较工具，不要与其他语言的表比较。";
        NOTATION:
            "Notation inside table cells is the same in every language, so the cells are identical across translations: \
    <code>med</code> median; <code>at 0</code> rows at GED 0; <code>rank</code> rank by coverage; <code>covered</code> coverage of those rows; \
    <code>of</code> out of; <code>nothing scored</code> no row scored; <code>of lines</code> share of output lines mapped; \
    <code>outputs unmapped</code> outputs with no mapped line; <code>(not) separated</code>, <code>reversed on common rows</code> \
    the order of two neighbouring tools (see Uncertainty); <code>vs</code> the tool it is compared with; <code>=</code> a shared rank.",
            "표 셀 안의 표기는 번역과 관계없이 모든 언어에서 같으므로 셀 내용은 언어마다 동일합니다: \
    <code>med</code> 중앙값, <code>at 0</code> GED가 0인 행 수, <code>rank</code> 커버리지 순위, <code>covered</code> 해당 행의 커버리지, \
    <code>of</code> 전체 중, <code>nothing scored</code> 채점된 행 없음, <code>of lines</code> 매핑된 출력 줄의 비율, \
    <code>outputs unmapped</code> 매핑된 줄이 없는 출력 수, <code>(not) separated</code>, <code>reversed on common rows</code> \
    이웃한 두 도구의 순서(불확실성 참고), <code>vs</code> 비교 대상 도구, <code>=</code> 공동 순위.",
            "表格单元格内的记号在所有语言中都相同，因此各译本的单元格内容完全一致：\
    <code>med</code> 中位数；<code>at 0</code> GED 为 0 的行数；<code>rank</code> 按覆盖率的排名；<code>covered</code> 这些行的覆盖率；\
    <code>of</code> 总数中；<code>nothing scored</code> 没有任何行被评分；<code>of lines</code> 已映射输出行的比例；\
    <code>outputs unmapped</code> 没有任何已映射行的输出数；<code>(not) separated</code>、<code>reversed on common rows</code> \
    两个相邻工具的先后关系（见“不确定性”）；<code>vs</code> 与之比较的工具；<code>=</code> 并列排名。";

        // column heads and labels
        ROWS: "rows", "행", "行数";
        RANK: "rank", "순위", "排名";
        TOOL: "tool", "도구", "工具";
        PRECISION: "precision", "정밀도", "精确率";
        RECALL: "recall", "재현율", "召回率";
        ENDS: "ends", "끝", "结束";
        START_F1_NO_UNWIND: "start F1 no unwind", "시작 F1 (언와인드 테이블 제거)", "起始 F1（去除展开表）";
        START_F1_AS_BUILT: "start F1 as built", "시작 F1 (빌드 그대로)", "起始 F1（原样构建）";
        ENDS_AS_BUILT: "ends as built", "끝 (빌드 그대로)", "结束（原样构建）";
        BINARIES_FAILED: "binaries failed", "실패한 바이너리", "失败的二进制文件";
        GED_SCORED: "GED distance <span class=mute>(scored rows)</span>", "GED 거리 <span class=mute>(채점된 행)</span>", "GED 距离 <span class=mute>（已评分行）</span>";
        COVERAGE: "coverage", "커버리지", "覆盖率";
        ON_COMMON: "on common rows <span class=mute>({0})</span>", "공통 행 기준 <span class=mute>({0})</span>", "共同行上 <span class=mute>（{0}）</span>";
        WITH_CF: "with control flow", "제어 흐름 있음", "含控制流";
        DELTA_NEXT: "&Delta; distance to next tool <span class=mute>(paired, 95% CI)</span>", "다음 도구와의 거리 차 &Delta; <span class=mute>(대응, 95% CI)</span>", "与下一工具的距离差 &Delta; <span class=mute>（配对，95% CI）</span>";
        ENDS_NO_UNWIND: "ends, no unwind", "끝 (언와인드 테이블 제거)", "结束（去除展开表）";
        COST_CPU: "cost (CPU ms / fn)", "비용 (CPU ms / 함수)", "开销（CPU ms / 函数）";
        PEAK_MEMORY: "peak memory", "최대 메모리", "峰值内存";
        LINE_MAPPINGS: "line mappings", "줄 매핑", "行映射";
        TRACK: "track", "트랙", "赛道";
        BINARIES: "binaries", "바이너리", "二进制文件";
        FUNCTIONS: "functions", "함수", "函数";
        CPU_MS_FN: "CPU ms / fn", "CPU ms / 함수", "CPU ms / 函数";
        MEDIAN_CPU: "median CPU s / binary", "CPU 중앙값 s / 바이너리", "CPU 中位数 s / 二进制文件";
        P90: "p90", "p90", "p90";
        MAX: "max", "최대", "最大";
        MEDIAN_MEMORY: "median memory", "메모리 중앙값", "内存中位数";
        FAILED_CALLS: "failed calls", "실패한 호출", "失败的调用";
        CONSTANTS_RECALL: "constants recall", "상수 재현율", "常量召回率";
        STRINGS_RECALL: "strings recall", "문자열 재현율", "字符串召回率";
        IMPORTED_CALLS: "imported calls", "임포트 함수 호출", "导入函数调用";
        CALL_ARGS: "call arguments", "호출 인자", "调用参数";
        MEMBER_ACCESSES: "member accesses", "멤버 접근", "成员访问";
        ARITY: "arity", "인자 개수", "参数个数";
        PARAM_TYPES: "parameter types", "매개변수 타입", "参数类型";
        RETURN_TYPE: "return type", "반환 타입", "返回类型";
        PERFECT_FB: "perfect (FreshBench CFG)", "완전 일치 (FreshBench CFG)", "完全一致（FreshBench CFG）";
        INTERVAL_95: "95% interval", "95% 구간", "95% 区间";
        PERFECT_JOERN: "perfect (Joern CFG)", "완전 일치 (Joern CFG)", "完全一致（Joern CFG）";
        TYPES_PERFECT: "types perfect", "타입 완전 일치", "类型完全一致";
        LOCALS_COVERAGE: "locals coverage", "지역 변수 커버리지", "局部变量覆盖率";
        BOTH_CFGS: "both CFGs", "두 CFG 모두", "两种 CFG 均一致";
        RECOMPILES: "recompiles", "재컴파일 성공", "可重新编译";
        BYTE_MATCH: "byte match", "바이트 일치", "字节一致";
        MEDIAN_NORMALIZED: "median normalized GED", "정규화 GED 중앙값", "归一化 GED 中位数";
        GED_COMMON: "GED on common rows", "공통 행의 GED", "共同行上的 GED";
        NO_OUTPUT: "no output", "출력 없음", "无输出";
        MISSING: "missing", "결과 누락", "结果缺失";
        UNSCORED: "unscored", "채점되지 않음", "未评分";
        UPPER_ONLY: "upper bound only", "상한만", "仅有上界";
        PARSE_RECOVERED: "parse recovered", "파싱 오류 복구됨", "解析时经错误恢复";
        JOERN_PARSE_RECOVERED: "Joern parse recovered", "Joern 파싱 오류 복구됨", "Joern 解析时经错误恢复";
        // Union stays the metric's name; only the qualifier is translated
        UNION_WITH_CONTROL_FLOW: "Union with control flow", "Union (제어 흐름 있음)", "Union（含控制流）";

        // the main metrics
        MAIN_H: "Main metrics", "주요 지표", "主要指标";
        MAIN_P:
            "<b>GED distance</b>: edits from the output's control-flow graph to the source's \
    (FreshBench CFG), mean, median and rows at 0, over the rows the tool scored. <b>Coverage</b>: the share of rows the tool scored, \
    ranked on its own. A row without a score is not charged into the distance: charging it the source graph made failing score better \
    than an output larger than the source (<a href=\"https://github.com/fission-systems/freshbench/issues/78\">#78</a>), so read the \
    distance next to coverage, never alone. <b>On common rows</b>: the distance over the rows every tool scored, the same functions for \
    every tool, so any two tools compare on equal ground there. Ranges show deterministic GED lower and upper bounds; the 95% CI is a statistical interval \
    that resamples unique functions (see Uncertainty below). Read the mean next to the median: a few large functions dominate the mean. <b>Rank</b>: by the mean distance \
    as measured over scored rows (the upper bound: the best edit script found, under the same search budget for every tool). \
    <b>≈</b>: the tool's bound range overlaps the range of a tool ranked next to it, so the true distances could order the two the \
    other way. \
    <b>With control flow</b>: the same over rows whose source has a branch or a loop. \
    <b>Function boundaries</b>: start F1 of the functions a tool finds by itself in the stripped binary, as built and with the unwind tables \
    removed (they hand out every boundary on x86-64 and AArch64); <b>ends</b>: share of true functions whose end it also found exactly, \
    without unwind tables. <b>Cost</b>: CPU milliseconds per function to decompile (the tool's whole process tree). \
    <b>Line mappings</b>: share of output lines the tool maps to an instruction of the function, and outputs with no mapped line, which are not \
    scored (every tool must say which instructions its lines came from). \
    Lower distance and cost, higher F1 and ends are better.",
            "<b>GED 거리</b>: 출력의 제어 흐름 그래프를 소스의 그래프(FreshBench CFG)로 바꾸는 편집 수로, \
    도구가 채점한 행에 대한 평균, 중앙값, 0인 행 수입니다. <b>커버리지</b>: 도구가 채점한 행의 비율이며, \
    따로 순위를 매깁니다. 점수가 없는 행은 거리에 넣지 않습니다. 그런 행에 소스 그래프만큼의 거리를 매기면 실패하는 편이 \
    소스보다 큰 출력을 내는 것보다 점수가 좋아졌기 때문입니다(<a href=\"https://github.com/fission-systems/freshbench/issues/78\">#78</a>). 그러므로 \
    거리는 반드시 커버리지와 함께 읽고, 단독으로 읽지 마십시오. <b>공통 행 기준</b>: 모든 도구가 채점한 행, 즉 모든 도구에 같은 함수에서의 거리이므로 \
    여기서는 어떤 두 도구든 같은 조건에서 비교됩니다. 범위는 결정론적인 GED 하한과 상한이고, 95% CI는 고유 함수를 \
    재표본 추출한 통계적 구간입니다(아래 불확실성 참고). 평균은 중앙값과 함께 읽으십시오. 소수의 큰 함수가 평균을 좌우합니다. <b>순위</b>: 채점된 행에서 \
    측정한 평균 거리(상한: 모든 도구에 같은 탐색 예산으로 찾은 최선의 편집 스크립트) 기준입니다. \
    <b>≈</b>: 도구의 하한–상한 범위가 바로 옆 순위 도구의 범위와 겹치므로, 실제 거리로는 두 도구의 순서가 \
    뒤바뀔 수 있습니다. \
    <b>제어 흐름 있음</b>: 소스에 분기나 루프가 있는 행에 대한 같은 값입니다. \
    <b>함수 경계</b>: 도구가 스트립된 바이너리에서 스스로 찾은 함수의 시작 F1로, 빌드 그대로인 경우와 언와인드 테이블을 \
    제거한 경우를 봅니다(x86-64와 AArch64에서는 언와인드 테이블이 모든 경계를 알려 줍니다). <b>끝</b>: 언와인드 테이블 없이 실제 함수 중 끝까지 정확히 찾은 비율입니다. \
    <b>비용</b>: 함수 하나를 디컴파일하는 데 든 CPU 밀리초(도구의 전체 프로세스 트리). \
    <b>줄 매핑</b>: 도구가 함수의 명령어에 매핑한 출력 줄의 비율, 그리고 매핑된 줄이 하나도 없는 출력의 수입니다. 그런 출력은 \
    채점하지 않습니다(모든 도구는 각 줄이 어느 명령어에서 왔는지 밝혀야 합니다). \
    거리와 비용은 낮을수록, F1과 끝은 높을수록 좋습니다.",
            "<b>GED 距离</b>：把输出的控制流图编辑成源码控制流图\
    （FreshBench CFG）所需的编辑次数，在工具已评分的行上给出均值、中位数和距离为 0 的行数。<b>覆盖率</b>：工具已评分行所占的比例，\
    单独排名。没有评分的行不计入距离：若按源码图向其计费，失败反而会比输出比源码更大的结果\
    得分更好（<a href=\"https://github.com/fission-systems/freshbench/issues/78\">#78</a>），因此\
    必须将距离与覆盖率一起阅读，切勿单独解读。<b>共同行上</b>：在所有工具都已评分的行上（对每个工具都是同一批函数）的距离，\
    因此任意两个工具在这里都处于同等条件下比较。范围表示确定性的 GED 下界与上界；95% CI 是对唯一函数重抽样得到的\
    统计区间（见下文“不确定性”）。请将均值与中位数一起阅读：少数大型函数主导了均值。<b>排名</b>：按在已评分行上\
    测得的平均距离（上界：在对所有工具相同的搜索预算下找到的最佳编辑脚本）。\
    <b>≈</b>：该工具的界限范围与排名相邻工具的范围重叠，因此按真实距离两者的顺序\
    可能颠倒。\
    <b>含控制流</b>：在源码含有分支或循环的行上的同一数值。\
    <b>函数边界</b>：工具在剥离符号的二进制文件中自行找到的函数的起始 F1，分别给出原样构建和去除展开表\
    后的结果（在 x86-64 和 AArch64 上展开表会直接给出所有边界）；<b>结束</b>：在去除展开表的情况下，真实函数中结束位置也被准确找到的比例。\
    <b>开销</b>：反编译每个函数所用的 CPU 毫秒数（工具的整个进程树）。\
    <b>行映射</b>：工具映射到该函数某条指令的输出行所占的比例，以及没有任何已映射行的输出数量，这些输出\
    不予评分（每个工具都必须说明其各行来自哪些指令）。\
    距离和开销越低越好，F1 和结束越高越好。";
        OVERLAP_TITLE: "bound ranges overlap with a neighbour", "하한–상한 범위가 이웃 도구와 겹침", "界限范围与相邻工具重叠";
        UNMEASURED_P:
            "{0} rows no tool scored are out of the distance (their source size is unknown).",
            "어떤 도구도 채점하지 못한 {0}개 행은 거리에서 제외됩니다(소스 크기를 알 수 없음).",
            "没有任何工具评分的 {0} 行不计入距离（其源码规模未知）。";
        COST_H: "Cost", "비용", "开销";
        COST_P:
            "CPU time is user + system of the tool's whole process tree; wall time depends on \
    how many binaries ran at once and on the machine, so compare CPU.",
            "CPU 시간은 도구의 전체 프로세스 트리의 user + system 시간입니다. 실제 경과 시간은 \
    동시에 실행한 바이너리 수와 머신에 따라 달라지므로 CPU 시간으로 비교하십시오.",
            "CPU 时间是工具整个进程树的 user + system 时间；挂钟时间取决于\
    同时运行的二进制文件数量和机器，因此请比较 CPU 时间。";

        // function boundaries
        BOUNDARIES_H: "Function boundaries", "함수 경계", "函数边界";
        BOUNDARIES_P:
            "Every tool that lists the functions of the stripped binary by \
    itself, the ones that take part in this track only included. Ranked by start F1 without unwind tables; equal F1 (to three decimals) shares \
    a rank (=). F1 is over every binary: a binary the tool failed on finds nothing. Ends: share of true functions whose end was found exactly.",
            "스트립된 바이너리의 함수를 스스로 나열하는 모든 도구이며, \
    이 트랙에만 참가하는 도구도 포함합니다. 언와인드 테이블을 제거한 시작 F1로 순위를 매기며, F1이 (소수점 셋째 자리까지) 같으면 \
    같은 순위(=)입니다. F1은 모든 바이너리에 대한 값이며, 도구가 실패한 바이너리에서는 아무것도 찾지 못한 것으로 봅니다. 끝: 실제 함수 중 끝을 정확히 찾은 비율.",
            "所有能自行列出剥离符号二进制文件中函数的工具，\
    包括只参加本赛道的工具。按去除展开表后的起始 F1 排名；F1（精确到小数点后三位）相同的\
    并列（=）。F1 针对所有二进制文件计算：工具失败的二进制文件视为什么也没找到。结束：真实函数中结束位置被准确找到的比例。";

        // recovery
        RECOVERY_H: "Recovery", "복원", "还原";
        RECOVERY_P:
            "What the source function prints that the output kept, counted on both \
    sides by the same parser: <b>constants</b> (integer and character literals other than -1, 0 and 1; another form of the same value, \
    <code>0xffffffff</code> for <code>-1</code>, is another value), <b>strings</b> (contents, escapes decoded), <b>imported calls</b> (calls to functions \
    the binary imports, by callee: the program's own functions have no name in a stripped binary, and a call the compiler inlined is in no tool's \
    output), <b>call arguments</b> (the same calls with the source's argument count) and <b>member accesses</b> (<code>p-&gt;x</code>, <code>s.x</code>; \
    counted, not matched by offset, so printing more than the source gains nothing). Recall is over every row whose source exists (a row without \
    a score keeps nothing); precision is over what scored outputs printed. Recall and precision are reported apart: neither ranks a tool alone. \
    Calls have no precision column: a callee the compiler inlined brings its calls into the caller's machine code but not into the caller's source, \
    so at -O1 and above every tool prints imported calls the source function does not have (<code>{0}</code> has the counts). \
    <b>Signature</b>, of scored rows with DWARF types: as many parameters as DWARF (<b>arity</b>), every parameter class right as well, \
    and the return type class where DWARF gives one. Auxiliary: the ranking above does not use them.",
            "소스 함수가 출력하는 것 중 디컴파일 출력에 남아 있는 것으로, 양쪽 모두 \
    같은 파서로 셉니다: <b>상수</b>(-1, 0, 1을 제외한 정수 및 문자 리터럴. 같은 값의 다른 표기, 예컨대 \
    <code>-1</code> 대신 <code>0xffffffff</code>는 다른 값으로 봅니다), <b>문자열</b>(내용, 이스케이프 해석 후), <b>임포트 함수 호출</b>(바이너리가 임포트하는 \
    함수에 대한 호출을 피호출자로 구분: 프로그램 자신의 함수는 스트립된 바이너리에서 이름이 없고, 컴파일러가 인라인한 호출은 어떤 도구의 \
    출력에도 없습니다), <b>호출 인자</b>(같은 호출이 소스와 같은 인자 개수를 갖는지), <b>멤버 접근</b>(<code>p-&gt;x</code>, <code>s.x</code>. \
    오프셋으로 대조하지 않고 개수만 세므로 소스보다 많이 출력해도 얻는 것이 없습니다). 재현율은 소스가 존재하는 모든 행에 대한 값이고(점수가 \
    없는 행은 아무것도 남기지 않은 것으로 봅니다), 정밀도는 채점된 출력이 출력한 것에 대한 값입니다. 재현율과 정밀도는 따로 보고하며, 어느 것도 단독으로 도구의 순위를 정하지 않습니다. \
    호출에는 정밀도 열이 없습니다. 컴파일러가 인라인한 피호출자는 그 호출을 호출자의 기계어에는 가져오지만 호출자의 소스에는 가져오지 않으므로, \
    -O1 이상에서는 모든 도구가 소스 함수에 없는 임포트 함수 호출을 출력합니다(개수는 <code>{0}</code>에 있습니다). \
    <b>시그니처</b>(DWARF 타입이 있는 채점된 행): DWARF와 같은 매개변수 개수(<b>인자 개수</b>), 모든 매개변수 클래스까지 일치, \
    그리고 DWARF가 반환 타입 클래스를 주는 경우 그것의 일치. 보조 지표이며 위의 순위에는 쓰이지 않습니다.",
            "源函数打印的内容中输出保留下来的部分，两侧\
    使用同一解析器计数：<b>常量</b>（除 -1、0、1 以外的整数和字符字面量；同一值的另一种写法，如以\
    <code>0xffffffff</code> 表示 <code>-1</code>，算作另一个值）、<b>字符串</b>（内容，转义已解码）、<b>导入函数调用</b>（对二进制文件所导入函数的调用，\
    按被调用者区分：程序自身的函数在剥离符号的二进制文件中没有名字，而被编译器内联的调用不会出现在任何工具的\
    输出中）、<b>调用参数</b>（同一调用且参数个数与源码相同）以及<b>成员访问</b>（<code>p-&gt;x</code>、<code>s.x</code>；\
    只计数、不按偏移匹配，因此打印得比源码多也得不到任何好处）。召回率针对所有存在源码的行（没有\
    评分的行视为什么也没保留）；精确率针对已评分输出所打印的内容。召回率和精确率分开报告：两者都不能单独决定工具的排名。\
    调用没有精确率列：被编译器内联的被调用者会把它的调用带入调用者的机器码，却不会带入调用者的源码，\
    因此在 -O1 及以上，每个工具都会打印源函数中没有的导入函数调用（计数见 <code>{0}</code>）。\
    <b>签名</b>（有 DWARF 类型的已评分行）：参数个数与 DWARF 相同（<b>参数个数</b>），且每个参数类别也正确，\
    以及 DWARF 给出返回类型类别时该类别正确。属于辅助指标：上面的排名不使用它们。";

        // quality against cost
        PARETO_H: "Quality against cost", "비용 대비 품질", "质量与开销";
        PARETO_P:
            "Mean GED distance {0} (lower is better) against decompile CPU \
    milliseconds per function (log scale). A filled point is on the front: no other tool has both a lower distance and a lower cost. \
    Each point's coverage is in its label.",
            "{0} 평균 GED 거리(낮을수록 좋음)를 함수당 디컴파일 CPU \
    밀리초(로그 척도)에 대해 그렸습니다. 채워진 점은 파레토 전선 위에 있습니다: 거리와 비용이 모두 더 낮은 다른 도구가 없습니다. \
    각 점의 커버리지는 라벨에 있습니다.",
            "{0}平均 GED 距离（越低越好）与每个函数的反编译 CPU \
    毫秒数（对数刻度）的关系。实心点位于帕累托前沿上：没有其他工具的距离和开销都更低。\
    每个点的覆盖率写在其标签中。";
        PARETO_COMMON: "on the {0} rows every tool scored", "모든 도구가 채점한 {0}개 행에서의", "在所有工具都已评分的 {0} 行上的";
        PARETO_OWN: "over the rows each tool scored", "각 도구가 채점한 행에서의", "在各工具自己已评分的行上的";
        PARETO_ARIA: "GED distance against CPU time per function", "함수당 CPU 시간 대비 GED 거리", "GED 距离与每个函数的 CPU 时间";
        AXIS_COST: "CPU ms per function (log)", "함수당 CPU ms (로그)", "每个函数的 CPU ms（对数）";
        AXIS_DISTANCE: "mean GED distance", "평균 GED 거리", "平均 GED 距离";

        PARTIAL_P:
            "Partial metrics (rows with no measurement, never counted as perfect): {0}.",
            "부분 지표(측정값이 없는 행이 있으며, 그런 행은 결코 완전 일치로 세지 않음): {0}.",
            "部分指标（含有未测量的行，这些行绝不计为完全一致）：{0}。";

        // the index page
        STAT_ROWS: "Evaluation rows", "평가 행", "评测行数";
        STAT_TOOLS: "Tools", "도구", "工具数";
        STAT_COMMON: "Common scored rows", "공통 채점 행", "共同评分行数";
        STAT_UNMEASURED: "Source size unavailable", "소스 크기 없음", "源码规模不可用";
        SECTIONS: "Result sections", "결과 섹션", "结果章节";
        NAV_BOUNDARIES: "Boundaries", "경계", "边界";
        NAV_AUXILIARY: "Auxiliary", "보조 지표", "辅助指标";
        NAV_ARCHITECTURE: "Architecture", "아키텍처", "架构";
        NAV_COMPILER: "Compiler", "컴파일러", "编译器";
        NAV_OPTIMIZATION: "Optimization", "최적화", "优化";
        AUX_H: "Auxiliary metrics", "보조 지표", "辅助指标";
        AUX_P:
            "Perfect rates on each metric family, including recompilation (byte match). \
    They are kept for comparison with other benchmarks and to show where a tool is exact; the ranking above does not use them. {0} rows, one per (function, build): the same source function appears once per architecture, \
    compiler and level, and some functions are copies of others, so rows are not distinct functions (published pages also show every table \
    with one function per clone group, under <code>dedup/</code>). A tool's rate is over all rows (no output and a missing result count as not perfect). \
    95% interval from resampling projects. {1} rows were scored by every tool; GED totals are over those.",
            "재컴파일(바이트 일치)을 포함한 각 지표 계열의 완전 일치율입니다. \
    다른 벤치마크와 비교하고 도구가 정확한 부분을 보여 주기 위해 남겨 두었으며, 위의 순위에는 쓰이지 않습니다. 행은 {0}개이며 (함수, 빌드)마다 하나입니다. 같은 소스 함수가 아키텍처, \
    컴파일러, 최적화 수준마다 한 번씩 나오고 일부 함수는 다른 함수의 복사본이므로, 행은 서로 다른 함수가 아닙니다(공개 페이지는 모든 표를 \
    클론 그룹당 함수 하나로 줄인 버전도 <code>dedup/</code> 아래에 보여 줍니다). 도구의 비율은 모든 행에 대한 값입니다(출력 없음과 결과 누락은 완전 일치가 아닌 것으로 셉니다). \
    95% 구간은 프로젝트를 재표본 추출해 구합니다. {1}개 행은 모든 도구가 채점했으며, GED 합계는 그 행들에 대한 값입니다.",
            "各指标族上的完全一致率，包括重新编译（字节一致）。\
    保留它们是为了与其他基准比较并显示工具在哪些地方完全准确；上面的排名不使用它们。共 {0} 行，每个（函数，构建）一行：同一个源函数在每种架构、\
    编译器和优化级别下各出现一次，而且有些函数是其他函数的副本，因此行并不是互不相同的函数（发布的页面还在 <code>dedup/</code> 下\
    给出每个克隆组只保留一个函数的全部表格）。工具的比率针对所有行（无输出和结果缺失都算作不完全一致）。\
    95% 区间通过对项目重抽样得到。所有工具都已评分的行有 {1} 行；GED 总计基于这些行。";
        // a corpus without a recompile column (`"recompile": false`, owner decision M2-D20)
        AUX_P_NO_RECOMPILE:
            "Perfect rates on each metric family. \
    They are kept for comparison with other benchmarks and to show where a tool is exact; the ranking above does not use them. {0} rows, one per (function, build): the same source function appears once per architecture, \
    compiler and level, and some functions are copies of others, so rows are not distinct functions (published pages also show every table \
    with one function per clone group, under <code>dedup/</code>). A tool's rate is over all rows (no output and a missing result count as not perfect). \
    95% interval from resampling projects. {1} rows were scored by every tool; GED totals are over those.",
            "각 지표 계열의 완전 일치율입니다. \
    다른 벤치마크와 비교하고 도구가 정확한 부분을 보여 주기 위해 남겨 두었으며, 위의 순위에는 쓰이지 않습니다. 행은 {0}개이며 (함수, 빌드)마다 하나입니다. 같은 소스 함수가 아키텍처, \
    컴파일러, 최적화 수준마다 한 번씩 나오고 일부 함수는 다른 함수의 복사본이므로, 행은 서로 다른 함수가 아닙니다(공개 페이지는 모든 표를 \
    클론 그룹당 함수 하나로 줄인 버전도 <code>dedup/</code> 아래에 보여 줍니다). 도구의 비율은 모든 행에 대한 값입니다(출력 없음과 결과 누락은 완전 일치가 아닌 것으로 셉니다). \
    95% 구간은 프로젝트를 재표본 추출해 구합니다. {1}개 행은 모든 도구가 채점했으며, GED 합계는 그 행들에 대한 값입니다.",
            "各指标族上的完全一致率。\
    保留它们是为了与其他基准比较并显示工具在哪些地方完全准确；上面的排名不使用它们。共 {0} 行，每个（函数，构建）一行：同一个源函数在每种架构、\
    编译器和优化级别下各出现一次，而且有些函数是其他函数的副本，因此行并不是互不相同的函数（发布的页面还在 <code>dedup/</code> 下\
    给出每个克隆组只保留一个函数的全部表格）。工具的比率针对所有行（无输出和结果缺失都算作不完全一致）。\
    95% 区间通过对项目重抽样得到。所有工具都已评分的行有 {1} 行；GED 总计基于这些行。";
        SIZE_H: "Perfect rate by function size (source CFG nodes)", "함수 크기별 완전 일치율 (소스 CFG 노드)", "按函数规模的完全一致率（源码 CFG 节点数）";
        SIZE_P: "GED grows with size; compare tools within a band.", "GED는 크기에 따라 커지므로, 도구는 같은 구간 안에서 비교하십시오.", "GED 随规模增长；请在同一区间内比较工具。";
        BY_ARCHITECTURE: "By architecture", "아키텍처별", "按架构";
        BY_COMPILER: "By compiler", "컴파일러별", "按编译器";
        BY_OPTIMIZATION: "By optimization", "최적화별", "按优化级别";
        PER_TOOL_P:
            "Per tool: where it can improve (rows another tool gets perfect, GED gap to the best other tool) - follow a tool's name above.",
            "도구별: 개선할 수 있는 부분(다른 도구가 완전 일치한 행, 가장 좋은 다른 도구와의 GED 격차)은 위에서 도구 이름을 따라가십시오.",
            "各工具：可改进之处（其他工具完全一致的行、与最佳其他工具的 GED 差距）——请点击上方的工具名称。";

        // a tool's gap page
        ALL_TOOLS: "All tools", "모든 도구", "所有工具";
        GAPS_P:
            "<b>{0}</b> against {1}. <b>Reachable</b>: another decompiler printed the source's control flow exactly (GED 0) \
    from the same stripped binary and {0} did not. <b>GED gap</b>: {0}'s GED minus the best other tool's on that row; GED from a budget-limited search is an upper bound, \
    so the <b>proven gap</b> uses {0}'s lower bound instead and rows where the bounds overlap are <b>inconclusive</b>. \
    These are similarity gaps, not correctness defects; open the output before acting on one.",
            "<b>{0}</b> 대 {1}. <b>도달 가능</b>: 같은 스트립된 바이너리에서 다른 디컴파일러는 소스의 제어 흐름을 정확히(GED 0) \
    출력했지만 {0}은(는) 그러지 못한 행. <b>GED 격차</b>: 그 행에서 {0}의 GED에서 가장 좋은 다른 도구의 GED를 뺀 값. 예산이 제한된 탐색으로 구한 GED는 상한이므로, \
    <b>입증된 격차</b>는 대신 {0}의 하한을 쓰고, 하한과 상한이 겹치는 행은 <b>판정 불가</b>입니다. \
    이것은 유사도의 격차이지 정확성 결함이 아닙니다. 조치하기 전에 출력을 직접 열어 보십시오.",
            "<b>{0}</b> 与 {1} 的比较。<b>可达到</b>：其他反编译器从同一个剥离符号的二进制文件准确打印出了源码的控制流（GED 0），\
    而 {0} 没有。<b>GED 差距</b>：该行上 {0} 的 GED 减去最佳其他工具的 GED；预算受限的搜索得到的 GED 是上界，\
    因此<b>已证明差距</b>改用 {0} 的下界，界限重叠的行为<b>无定论</b>。\
    这些是相似度差距，而不是正确性缺陷；采取行动之前请先打开输出查看。";
        VALUE: "value", "값", "值";
        PERFECT: "perfect", "완전 일치", "完全一致";
        REACHABLE: "reachable", "도달 가능", "可达到";
        NO_SCORE_OTHER: "no score where another tool scored", "다른 도구는 채점됐지만 점수 없음", "其他工具已评分而本工具无评分";
        GED_BOTH: "GED on rows both scored ({0})", "둘 다 채점한 행의 GED ({0})", "双方都已评分的行上的 GED（{0}）";
        BEST_OF_ALL: "per-row best of all tools on those rows", "그 행들에서 행별로 모든 도구 중 최선", "这些行上各行所有工具中的最佳值";
        GAP_TO_BEST: "gap to the best other tool", "가장 좋은 다른 도구와의 격차", "与最佳其他工具的差距";
        OF_WHICH_PROVEN: "of which proven (lower bound)", "그중 입증된 격차 (하한)", "其中已证明的（下界）";
        INCONCLUSIVE_GAP: "rows with an inconclusive gap", "격차를 판정할 수 없는 행", "差距无定论的行";
        BY_SIZE: "By function size", "함수 크기별", "按函数规模";
        BY_OUTCOME: "By outcome", "결과 유형별", "按结果类别";
        BY_TAG: "By shape tag", "형태 태그별", "按形态标签";
        GED_GAP: "GED gap", "GED 격차", "GED 差距";
        PROVEN_GAP: "proven gap", "입증된 격차", "已证明差距";
        INCONCLUSIVE_ROWS: "inconclusive rows", "판정 불가 행", "无定论行";
        NO_SCORE: "no score", "점수 없음", "无评分";
        WORST_ROWS: "worst rows (gap)", "가장 나쁜 행 (격차)", "最差的行（差距）";
        TAGS_P:
            "Shape tags compare what the output prints with the source; a row counts under each of its tags, so tag totals overlap.",
            "형태 태그는 출력이 출력하는 것을 소스와 비교합니다. 한 행은 자신의 모든 태그 아래에 세어지므로 태그별 합계는 겹칩니다.",
            "形态标签将输出打印的内容与源码比较；一行会计入它的每个标签，因此各标签的合计有重叠。";
        GAPS_TITLE: "{0}: where {1} can improve", "{0}: {1}의 개선 여지", "{0}：{1} 的可改进之处";

        // uncertainty (intervals.rs)
        REVERSED_TITLE:
            "on the rows both tools scored the next tool is closer; this one ranks first on its own scored rows only",
            "두 도구가 모두 채점한 행에서는 다음 도구가 더 가깝고, 이 도구는 자신이 채점한 행에서만 앞섭니다",
            "在两个工具都已评分的行上下一个工具更接近；本工具只在自己已评分的行上排在前面";
        OVERLAP_INTERVAL_TITLE: "the paired difference's interval contains 0", "대응 차이의 구간이 0을 포함함", "配对差值的区间包含 0";
        UNCERTAINTY_H: "Uncertainty and clustering", "불확실성과 군집", "不确定性与聚类";
        UNCERTAINTY_P:
            "Rows are not independent: one source function \
    appears once per architecture, compiler and level, and renamed copies of it in other projects are correlated with it. \
    The intervals below resample <b>{0} unique functions</b> (the unit that repeats across builds; with <code>--dedup</code> \
    renamed copies are one function) or <b>{1} projects</b> (two separate one-level bootstraps, not nested), {2} times each with a fixed seed, and give the 2.5% and 97.5% percentiles. \
    Every tool is resampled with the same draws, so a difference between two tools is a paired difference. \
    <b>Micro</b> weighs every row equally. <b>Macro</b> weighs every function (or project) equally: the mean of the per-function \
    (per-project) means, so a function with many builds counts once. Where the micro and the macro average differ, the large \
    clusters differ from the small ones.",
            "행은 서로 독립적이지 않습니다: 하나의 소스 함수가 \
    아키텍처, 컴파일러, 최적화 수준마다 한 번씩 나타나고, 다른 프로젝트에 있는 이름만 바꾼 복사본도 그 함수와 상관됩니다. \
    아래 구간은 <b>고유 함수 {0}개</b>(빌드마다 반복되는 단위. <code>--dedup</code>을 쓰면 \
    이름만 바꾼 복사본은 한 함수입니다) 또는 <b>프로젝트 {1}개</b>(중첩되지 않은 두 개의 별도 1단계 부트스트랩)를 고정된 시드로 각각 {2}번 재표본 추출하여 2.5%와 97.5% 백분위수를 제시합니다. \
    모든 도구는 같은 추출로 재표본 추출되므로 두 도구 사이의 차이는 대응 차이입니다. \
    <b>마이크로</b> 평균은 모든 행에 같은 가중치를 줍니다. <b>매크로</b> 평균은 모든 함수(또는 프로젝트)에 같은 가중치를 줍니다: 함수별\
    (프로젝트별) 평균의 평균이므로 빌드가 많은 함수도 한 번만 셉니다. 마이크로 평균과 매크로 평균이 다른 곳에서는 큰 \
    군집과 작은 군집이 다르게 나타납니다.",
            "各行并不相互独立：同一个源函数\
    在每种架构、编译器和优化级别下各出现一次，其他项目中改名后的副本也与它相关。\
    下面的区间对 <b>{0} 个唯一函数</b>（跨构建重复出现的单位；使用 <code>--dedup</code> 时\
    改名副本算作一个函数）或 <b>{1} 个项目</b>（两个独立的单层自助法，不嵌套）以固定种子各重抽样 {2} 次，并给出 2.5% 和 97.5% 百分位数。\
    所有工具使用相同的抽样，因此两个工具之间的差值是配对差值。\
    <b>微平均</b>对每一行赋予相同权重。<b>宏平均</b>对每个函数（或项目）赋予相同权重：即各函数\
    （各项目）均值的均值，因此构建很多的函数也只计一次。微平均与宏平均不同之处，说明大\
    聚类与小聚类之间存在差异。";
        ALL_SEPARATED_P:
            "Every pair of neighbouring tools in the ranking is separated: on the rows both scored, the first tool is closer \
    to the source, and the interval of the paired difference of the mean distance lies below 0 when resampling functions and \
    when resampling projects.",
            "순위에서 이웃한 모든 도구 쌍이 분리됩니다: 둘 다 채점한 행에서 앞선 도구가 소스에 \
    더 가깝고, 평균 거리의 대응 차이 구간이 함수를 재표본 추출할 때와 \
    프로젝트를 재표본 추출할 때 모두 0보다 아래에 있습니다.",
            "排名中每一对相邻工具都是可区分的：在双方都已评分的行上，前一个工具更接近\
    源码，并且无论对函数重抽样还是\
    对项目重抽样，平均距离配对差值的区间都位于 0 以下。";
        CAVEAT_P:
            "<b>Ranking caveat.</b> Neighbouring tools whose paired difference does not exclude 0, so the data do not \
    establish their order: {0}.",
            "<b>순위 주의.</b> 대응 차이의 구간이 0을 배제하지 않는 이웃 도구들로, 데이터로는 \
    이들의 순서를 확정할 수 없습니다: {0}.",
            "<b>排名提示。</b>以下相邻工具的配对差值区间不排除 0，因此数据无法\
    确定它们的先后：{0}。";
        NO_INTERVAL_P:
            "<b>No interval.</b> Neighbouring tools with no common rows (no row both scored) or fewer than 2 \
    clusters of them, so nothing establishes their order: {0}.",
            "<b>구간 없음.</b> 공통 행이 없거나(둘 다 채점한 행이 없음) 그런 행의 군집이 2개 \
    미만인 이웃 도구들로, 이들의 순서를 확정할 근거가 없습니다: {0}.",
            "<b>无区间。</b>以下相邻工具没有共同行（没有双方都已评分的行）或这些行的聚类少于 2 \
    个，因此无法确定它们的先后：{0}。";
        REVERSED_P:
            "<b>Reversed on common rows.</b> The first tool of each pair ranks ahead by its mean over the rows it scored, \
    but on the rows both tools scored the second is closer to the source, and the interval excludes 0: the first ranks ahead \
    because it scores fewer or easier rows (see coverage). Pairs: {0}.",
            "<b>공통 행에서 역전.</b> 각 쌍의 첫 도구는 자신이 채점한 행의 평균으로는 앞서지만, \
    두 도구가 모두 채점한 행에서는 두 번째 도구가 소스에 더 가깝고 그 구간이 0을 배제합니다: 첫 도구가 앞서는 것은 \
    더 적거나 더 쉬운 행을 채점했기 때문입니다(커버리지 참고). 쌍: {0}.",
            "<b>在共同行上逆转。</b>每对中的第一个工具按其自身已评分行上的均值排在前面，\
    但在两个工具都已评分的行上，第二个工具更接近源码，且区间排除 0：第一个工具排在前面\
    是因为它评分的行更少或更容易（见覆盖率）。工具对：{0}。";
        UNDEFINED_P:
            "{0} bootstrap replicates, over all intervals below, drew no row of a statistic's population (for example no row both tools scored) \
    and are left out of that interval; <code>summary.json</code> has the counts per view.",
            "아래 모든 구간을 통틀어 {0}개의 부트스트랩 반복이 어떤 통계량의 모집단에서 행을 하나도 뽑지 못했고(예: 두 도구가 모두 채점한 행이 없음) \
    그 구간에서 제외되었습니다. 보기별 개수는 <code>summary.json</code>에 있습니다.",
            "在下面所有区间中，共有 {0} 次自助法重复没有抽到某个统计量总体中的任何行（例如没有两个工具都已评分的行），\
    因此从该区间中剔除；各视图的计数见 <code>summary.json</code>。";
        MEAN_MICRO: "mean distance, micro", "평균 거리, 마이크로", "平均距离，微平均";
        PER_FUNCTION_MACRO: "per-function macro", "함수별 매크로", "按函数宏平均";
        PER_PROJECT_MACRO: "per-project macro", "프로젝트별 매크로", "按项目宏平均";
        PERFECT_MICRO: "perfect rate, micro", "완전 일치율, 마이크로", "完全一致率，微平均";
        MICRO_P:
            "Mean distance is over the rows the tool scored; the perfect rate is over all rows. \
    Micro intervals resample functions; the per-function macro resamples functions, the per-project macro resamples projects.",
            "평균 거리는 도구가 채점한 행에 대한 값이고, 완전 일치율은 모든 행에 대한 값입니다. \
    마이크로 구간은 함수를 재표본 추출하고, 함수별 매크로는 함수를, 프로젝트별 매크로는 프로젝트를 재표본 추출합니다.",
            "平均距离针对工具已评分的行；完全一致率针对所有行。\
    微平均区间对函数重抽样；按函数宏平均对函数重抽样，按项目宏平均对项目重抽样。";
        NEIGHBOURS: "neighbours", "이웃 도구", "相邻工具";
        COMMON_SCORED: "common scored rows", "공통 채점 행", "共同评分行";
        D_MEAN_FUNCTIONS: "&Delta; mean distance, functions", "&Delta; 평균 거리, 함수", "&Delta; 平均距离，函数";
        D_MEAN_PROJECTS: "&Delta; mean distance, projects", "&Delta; 평균 거리, 프로젝트", "&Delta; 平均距离，项目";
        D_PERFECT_FUNCTIONS: "&Delta; perfect rate (points), functions", "&Delta; 완전 일치율 (%p), 함수", "&Delta; 完全一致率（百分点），函数";
        D_PERFECT_PROJECTS: "&Delta; perfect rate (points), projects", "&Delta; 완전 일치율 (%p), 프로젝트", "&Delta; 完全一致率（百分点），项目";
        ORDER: "order", "순서", "先后";
        DELTA_P:
            "&Delta; = first tool minus second tool, with its 95% interval; bold when the interval excludes 0. \
    A negative distance difference means the first tool is closer to the source. The distance difference is over the rows both \
    tools scored.",
            "&Delta; = 첫 도구 값 빼기 두 번째 도구 값이며 95% 구간을 함께 표시합니다. 구간이 0을 배제하면 굵게 표시합니다. \
    거리 차가 음수이면 첫 도구가 소스에 더 가깝다는 뜻입니다. 거리 차는 두 \
    도구가 모두 채점한 행에 대한 값입니다.",
            "&Delta; = 第一个工具减去第二个工具，并附 95% 区间；区间排除 0 时加粗显示。\
    距离差为负表示第一个工具更接近源码。距离差针对两个\
    工具都已评分的行。";
        EVERY_PAIR: "Every pair of tools", "모든 도구 쌍", "所有工具对";
        M_MEAN_FUNCTIONS:
            "&Delta; mean distance, resampling functions (row tool minus column tool)",
            "&Delta; 평균 거리, 함수 재표본 추출 (행의 도구 빼기 열의 도구)",
            "&Delta; 平均距离，对函数重抽样（行工具减去列工具）";
        M_MEAN_PROJECTS: "&Delta; mean distance, resampling projects", "&Delta; 평균 거리, 프로젝트 재표본 추출", "&Delta; 平均距离，对项目重抽样";
        M_PERFECT_FUNCTIONS: "&Delta; perfect rate in points, resampling functions", "&Delta; 완전 일치율 (%p), 함수 재표본 추출", "&Delta; 完全一致率（百分点），对函数重抽样";
        M_PERFECT_PROJECTS: "&Delta; perfect rate in points, resampling projects", "&Delta; 완전 일치율 (%p), 프로젝트 재표본 추출", "&Delta; 完全一致率（百分点），对项目重抽样";
    }
}

/// The at-a-glance block at the top of the sample page and of the report
/// index (`glance.rs`, `report::glance_panels`).
pub mod glance {
    use super::Text;
    texts! {
        H: "At a glance", "한눈에 보기", "一览";
        P_SAMPLE:
            "The tables below as small charts, for the tools run on the sample, each chart with its best tool first; rescored tools are only in their own table. \
    Each bar uses its table's denominator; n/a is no value, not zero, and comes last. These numbers are not M1's.",
            "샘플에서 실행한 도구에 대해 아래 표를 작은 차트로 보여 주며, 차트마다 가장 좋은 도구가 맨 위에 옵니다. 다시 채점한 도구는 그 도구들의 표에만 있습니다. \
    막대마다 해당 표의 분모를 쓰며, n/a는 0이 아니라 값이 없다는 뜻이고 맨 아래에 둡니다. 이 수치는 M1의 수치가 아닙니다.",
            "以小图表展示下方各表中在样本上运行的工具，每个图表中最好的工具排在最前；重新评分的工具只出现在它们自己的表格中。\
    每个条形使用其表格的分母；n/a 表示没有数值，而不是零，排在最后。这些数字不是 M1 的。";
        P_REPORT:
            "The tables below as small charts, each chart with its best tool first. \
    Each bar uses its table's denominator; n/a is no value, not zero, and comes last.",
            "아래 표를 작은 차트로 보여 주며, 차트마다 가장 좋은 도구가 맨 위에 옵니다. \
    막대마다 해당 표의 분모를 쓰며, n/a는 0이 아니라 값이 없다는 뜻이고 맨 아래에 둡니다.",
            "以小图表展示下方各表，每个图表中最好的工具排在最前。\
    每个条形使用其表格的分母；n/a 表示没有数值，而不是零，排在最后。";
        PERFECT: "Perfect rate", "완전 일치율", "完全一致率";
        MEAN_GED: "Mean GED", "평균 GED", "平均 GED";
        MEAN_GED_COMMON: "Mean GED on common rows", "공통 행의 평균 GED", "共同行上的平均 GED";
        TYPES: "Types perfect", "타입 완전 일치", "类型完全一致";
        RECOMPILE: "Recompiles", "재컴파일 성공", "可重新编译";
        BOUNDARY_F1: "Boundary start F1, no unwind tables", "경계 시작 F1, 언와인드 테이블 없음", "边界起始 F1，无展开表";
        CPU_MS: "CPU per function", "함수당 CPU", "每函数 CPU";
        UNIT_PCT: "%", "%", "%";
        UNIT_EDITS: "edits", "편집 수", "编辑次数";
        UNIT_MS: "ms", "ms", "ms";
        HIGHER: "higher is better", "높을수록 좋음", "越高越好";
        LOWER: "lower is better", "낮을수록 좋음", "越低越好";
        NA: "n/a", "n/a", "n/a";
        SEE_TABLE: "See the table", "표 보기", "查看表格";
        CHIP_RUN: "run {0}, {1}", "실행 {0}, {1}", "运行 {0}，{1}";
        CHIP_COMMIT: "commit {0}", "커밋 {0}", "提交 {0}";
        CHIP_SCORER: "scorer {0}", "채점기 {0}", "评分器 {0}";
        CHIP_TOOLS: "{0} tools", "도구 {0}개", "{0} 个工具";
        // the auxiliary table's other columns as charts (`report::aux_panels`)
        AUX_PERFECT_CF: "Perfect, with control flow", "완전 일치, 제어 흐름 있음", "完全一致，含控制流";
        AUX_JOERN: "Perfect (Joern CFG)", "완전 일치 (Joern CFG)", "完全一致（Joern CFG）";
        AUX_LOCALS: "Locals coverage", "지역 변수 커버리지", "局部变量覆盖率";
        AUX_UNION: "Union", "Union", "Union";
        AUX_UNION_CF: "Union with control flow", "Union (제어 흐름 있음)", "Union（含控制流）";
        AUX_INTERSECTION: "Intersection", "Intersection", "Intersection";
        AUX_BOTH_CFGS: "Both CFGs agree", "두 CFG 모두 일치", "两种 CFG 均一致";
        AUX_STRICT: "strict", "strict", "strict";
        AUX_BYTE_MATCH: "Byte match after recompiling", "재컴파일 후 바이트 일치", "重新编译后字节一致";
        AUX_MEDIAN_NORMALIZED: "Median normalized GED", "정규화 GED 중앙값", "归一化 GED 中位数";
        AUX_GED_COMMON: "Total GED on common rows", "공통 행의 GED 합계", "共同行上的 GED 总和";
        UNIT_RATIO: "ratio", "비율", "比值";
        // the three-metric side-by-side view (`report::metric_facets_block`)
        FACETS_H: "Three metrics side by side", "세 지표 나란히 보기", "三项指标并排查看";
        FACETS_P:
            "Each ranked tool occupies one row: mean GED over the rows it scored, coverage and perfect rate. \
    Each column is a shared track over the tools' values, its endpoints give the bounds and its arrow the better direction. \
    No combined score is made: the view only shows where each tool stands on the three.",
            "순위가 매겨진 도구마다 행 하나를 차지합니다: 각 도구가 채점한 행의 평균 GED, 커버리지, 완전 일치율입니다. \
    각 열은 도구들의 값 범위를 공유하는 트랙이며, 양 끝이 범위를 알려 주고 화살표가 좋은 방향을 나타냅니다. \
    합산 점수는 만들지 않습니다. 이 그림은 세 지표에서 각 도구가 어디에 있는지만 보여 줍니다.",
            "每个已排名的工具占一行：其已评分行上的平均 GED、覆盖率和完全一致率。\
    每一列是覆盖各工具取值的共享轨道，两端给出范围，箭头标出更好的方向。\
    不计算综合分数：此图只显示每个工具在三项指标上的位置。";
        FACETS_ITEM: "{0}: mean GED {1}, coverage {2}, perfect {3}", "{0}: 평균 GED {1}, 커버리지 {2}, 완전 일치 {3}", "{0}：平均 GED {1}，覆盖率 {2}，完全一致 {3}";
        FACETS_AX_GED: "mean GED", "평균 GED", "平均 GED";
        FACETS_AX_COVERAGE: "coverage", "커버리지", "覆盖率";
        FACETS_AX_PERFECT: "perfect rate", "완전 일치율", "完全一致率";
    }
}

/// The tabs and charts of the leaderboard page (`dashboard.rs`).
pub mod dash {
    use super::Text;
    texts! {
        TAB_RANK: "Ranking", "순위", "排名";
        TAB_QUALITY: "Quality", "품질", "质量";
        TAB_COST: "Cost", "비용", "开销";
        TAB_BREAKDOWN: "Size and platform", "크기·플랫폼", "规模与平台";
        TAB_RUN: "Run status", "실행 상태", "运行状态";
        RANK_ARIA: "Ranking by distance to source", "원본과의 거리 순위", "按与源码距离的排名";
        DISTANCE: "Distance to source (lower is better)", "원본과의 거리 (낮을수록 좋음)", "与源码的距离（越低越好）";
        COVERAGE: "Scored rows", "채점 비율", "评分覆盖率";
        PERFECT: "Perfect, all rows", "완전 일치 (전체 행)", "完全一致（全部行）";
        CAVEAT:
            "Each distance is over the rows that tool scored, so read it with the coverage beside it. \u{2248}: the bounds overlap a neighbour's; a dashed line marks a gap with no overlap between the tools above and below it. Closeness to the source is not correctness.",
            "거리는 각 도구가 채점한 행만으로 계산하므로 옆의 채점 비율과 함께 읽으십시오. \u{2248}: 이웃 도구와 범위가 겹칩니다. 점선은 위아래 도구 그룹의 범위가 겹치지 않는 경계입니다. 원본과 가깝다는 것은 출력이 올바르다는 뜻이 아닙니다.",
            "每个距离只基于该工具已评分的行，请结合旁边的覆盖率阅读。\u{2248}：区间与相邻工具重叠；虚线标示上下两组工具的区间互不重叠的分界。与源码接近并不代表输出正确。";
        DIFF_H: "Neighbours in the ranking", "순위에서 이웃한 도구의 차이", "排名相邻工具的差异";
        DIFF_SEPARATED: "separated", "분리됨", "已分离";
        DIFF_REVERSED: "reversed on common rows", "공통 행에서 역전", "在共同行上逆转";
        DIFF_NOT_SEPARATED: "not separated", "분리되지 않음", "未分离";
        DIFF_P:
            "Distance of the first tool minus the second on the rows both scored, with its 95% interval. Left of the middle: the first is closer to the source.",
            "두 도구가 모두 채점한 행에서 앞 도구의 거리에서 뒤 도구의 거리를 뺀 값과 95% 구간입니다. 가운데보다 왼쪽이면 앞 도구가 원본에 더 가깝습니다.",
            "在两者都评分的行上，前一工具的距离减去后一工具的距离及其 95% 区间。位于中线左侧表示前者更接近源码。";
        SHOW_TABLE: "Show the table", "표로 보기", "查看表格";
        OUTCOME_H: "What happened to every row", "모든 행의 처리 결과", "每一行的处理结果";
        HEAT_P:
            "Darker is a higher perfect rate, within each table.",
            "표 안에서 색이 진할수록 완전 일치율이 높습니다.",
            "在同一张表内，颜色越深完全一致率越高。";
        MAPPINGS_COVERAGE: "Line mappings coverage", "줄 매핑 커버리지", "行映射覆盖率";
        MEAN_GED_CF: "Mean distance, with control flow", "평균 거리, 제어 흐름 있음", "平均距离，含控制流";
        COST_P90_CPU: "p90 CPU s / binary", "CPU p90 s / 바이너리", "CPU p90 s / 二进制文件";
        COST_MAX_CPU: "max CPU s / binary", "CPU 최대 s / 바이너리", "CPU 最大 s / 二进制文件";
        BOUNDARY_PRECISION: "Boundary start precision, no unwind", "경계 시작 정밀도, 언와인드 테이블 제거", "边界起始精确率，去除展开表";
        BOUNDARY_RECALL: "Boundary start recall, no unwind", "경계 시작 재현율, 언와인드 테이블 제거", "边界起始召回率，去除展开表";
        BOUNDARY_ENDS: "Boundary ends, no unwind", "경계 끝, 언와인드 테이블 제거", "边界结束，去除展开表";
        BOUNDARY_START_AS_BUILT: "Boundary start F1, as built", "경계 시작 F1, 빌드 그대로", "边界起始 F1，原样构建";
        BOUNDARY_ENDS_AS_BUILT: "Boundary ends, as built", "경계 끝, 빌드 그대로", "边界结束，原样构建";
        REC_CONSTANTS_PRECISION: "Constants precision", "상수 정밀도", "常量精确率";
        REC_STRINGS_PRECISION: "Strings precision", "문자열 정밀도", "字符串精确率";
        UNCERTAINTY_P:
            "Estimates with 95% clustered bootstrap intervals. Micro averages weight rows; macro averages weight each function or project equally.",
            "95% 군집화 부트스트랩 구간과 함께 표시한 추정값입니다. 마이크로 평균은 행에 가중치를 주고, 매크로 평균은 각 함수나 프로젝트에 같은 가중치를 줍니다.",
            "估计值及 95% 聚类自助法区间。微平均按行加权；宏平均对每个函数或项目等权加权。";
        UNC_MEAN_MICRO: "Mean distance, micro (95% CI)", "평균 거리, 마이크로 (95% CI)", "平均距离，微平均（95% CI）";
        UNC_MEAN_FUNCTION: "Mean distance, per-function macro (95% CI)", "평균 거리, 함수별 매크로 (95% CI)", "平均距离，按函数宏平均（95% CI）";
        UNC_MEAN_PROJECT: "Mean distance, per-project macro (95% CI)", "평균 거리, 프로젝트별 매크로 (95% CI)", "平均距离，按项目宏平均（95% CI）";
        UNC_PERFECT_MICRO: "Perfect rate, micro (95% CI)", "완전 일치율, 마이크로 (95% CI)", "完全一致率，微平均（95% CI）";
        UNC_PERFECT_FUNCTION: "Perfect rate, per-function macro (95% CI)", "완전 일치율, 함수별 매크로 (95% CI)", "完全一致率，按函数宏平均（95% CI）";
        UNC_PERFECT_PROJECT: "Perfect rate, per-project macro (95% CI)", "완전 일치율, 프로젝트별 매크로 (95% CI)", "完全一致率，按项目宏平均（95% CI）";
    }
}

/// The sample section (`/sample/`, `sample.rs`).
pub mod sample {
    use super::Text;
    texts! {
        NAV: "Sample set", "샘플 세트", "样本集";
        FOOTER:
            "Generated by <code>freshbench sample site</code> from sample-set result rows. \
    <a href=\"https://github.com/fission-systems/freshbench\">Source and method</a>.",
            "샘플 세트 결과 행으로부터 <code>freshbench sample site</code>가 생성했습니다. \
    <a href=\"https://github.com/fission-systems/freshbench\">소스와 방법</a>.",
            "由 <code>freshbench sample site</code> 根据样本集结果行生成。\
    <a href=\"https://github.com/fission-systems/freshbench\">源码与方法</a>。";
        EYEBROW: "Research benchmark / sample set", "연구용 벤치마크 / 샘플 세트", "研究基准 / 样本集";
        BANNER:
            "Sample set ({0}: {1} rows, {2} distinct functions, {3} builds) \u{2014} ranked on the sample, not M1's ranking",
            "샘플 세트 ({0}: 행 {1}개, 서로 다른 함수 {2}개, 빌드 {3}개) \u{2014} 샘플 기준 순위이며 M1의 순위가 아닙니다",
            "样本集（{0}：{1} 行，{2} 个不同函数，{3} 个构建）\u{2014} 样本上的排名，不是 M1 的排名";
        LEDE:
            "A small, fixed part of M1 ({0} rows in {1} binaries of {2} projects) for checking a tool in minutes.",
            "도구를 몇 분 안에 점검하기 위한 M1의 작은 고정된 일부입니다({2}개 프로젝트의 바이너리 {1}개에 있는 행 {0}개).",
            "M1 中一个固定的小子集（{2} 个项目的 {1} 个二进制文件中的 {0} 行），用于在几分钟内检查一个工具。";
        STATUS:
            "ranked on the sample by mean GED, as on the leaderboard \u{00b7} these numbers are not M1's",
            "리더보드와 같이 평균 GED로 매긴 샘플 기준 순위 \u{00b7} 이 수치는 M1의 수치가 아님",
            "与排行榜一样按平均 GED 得出的样本排名 \u{00b7} 这些数字不是 M1 的";
        INTRO:
            "<p><b>A ranking on the sample, not the leaderboard.</b></p><ul>\
    <li>Rows are chosen without any tool's output or score, but not to resemble M1: the sample's numbers are not M1's.</li>\
    <li>Nothing here enters the official table, its ranking or its Pareto chart.</li>\
    <li>Tools run on the sample are ranked as on the leaderboard, by mean GED over the rows each scored. \
    Tools rescored from sweep outputs are not like for like and are listed unranked.</li></ul>\
    <p><a href=\"../index.html\">Official leaderboard</a> \u{00b7} <a href=\"{0}\">How the sample is made</a> \u{00b7} <a href=\"{1}\">Biases to know before reading a number</a></p>",
            "<p><b>샘플 기준 순위이며, 리더보드가 아닙니다.</b></p><ul>\
    <li>행은 어떤 도구의 출력이나 점수도 보지 않고 고르지만, M1을 닮도록 고른 것은 아닙니다: 샘플의 수치는 M1의 수치가 아닙니다.</li>\
    <li>여기의 어떤 것도 공식 표, 그 순위, 그 파레토 차트에 들어가지 않습니다.</li>\
    <li>샘플에서 실행한 도구는 리더보드와 같이 각자 채점된 행의 평균 GED로 순위를 매깁니다. \
    스윕 출력을 다시 채점한 도구는 같은 조건이 아니므로 순위 없이 나열합니다.</li></ul>\
    <p><a href=\"../index.html\">공식 리더보드</a> \u{00b7} <a href=\"{0}\">샘플을 만드는 방법</a> \u{00b7} <a href=\"{1}\">수치를 읽기 전에 알아야 할 편향</a></p>",
            "<p><b>这是样本上的排名，不是排行榜。</b></p><ul>\
    <li>这些行的选取没有参考任何工具的输出或分数，但也不是为了与 M1 相似：样本的数字不是 M1 的数字。</li>\
    <li>这里的任何内容都不会进入官方表格、其排名或其帕累托图。</li>\
    <li>在样本上运行的工具与排行榜一样，按各自已评分行上的平均 GED 排名。\
    基于全量运行输出重新评分的工具条件不同，不参与排名，仅列出。</li></ul>\
    <p><a href=\"../index.html\">官方排行榜</a> \u{00b7} <a href=\"{0}\">样本如何生成</a> \u{00b7} <a href=\"{1}\">阅读数字前需要了解的偏差</a></p>";
        PARTIAL:
            "<b>Partial.</b> {0} of {1} sample rows are left out for every tool because a tool shown has no output for their binary; the {2} rows left are the same for all tools.",
            "<b>부분 결과.</b> 표시된 도구 중 하나가 해당 바이너리에 대한 출력이 없어 샘플 행 {1}개 중 {0}개를 모든 도구에서 제외했습니다. 남은 {2}개 행은 모든 도구에 같습니다.",
            "<b>部分结果。</b>由于所展示的某个工具没有相应二进制文件的输出，{1} 个样本行中有 {0} 行对所有工具都被排除；剩下的 {2} 行对所有工具相同。";
        PARTIAL_SWEEP:
            "<b>PARTIAL sweep.</b> The sweep the other tools' outputs come from ({0}) is incomplete: only its successful evaluate runs were used. Not used (architecture and track): {1}.",
            "<b>부분 스윕.</b> 다른 도구들의 출력을 가져온 스윕({0})이 완전하지 않습니다: 성공한 evaluate 실행만 사용했습니다. 사용하지 않은 것(아키텍처와 트랙): {1}.",
            "<b>不完整的全量运行。</b>其他工具输出所来自的全量运行（{0}）不完整：只使用了其中成功的 evaluate 运行。未使用的（架构和赛道）：{1}。";
        NO_OTHERS:
            "<b>No other tools' outputs were available</b> for this run: {0}. This section shows only the tools run on the sample.",
            "<b>이번 실행에는 다른 도구들의 출력이 없었습니다</b>: {0}. 이 섹션은 샘플에서 실행한 도구만 보여 줍니다.",
            "<b>本次运行没有可用的其他工具输出</b>：{0}。本节只展示在样本上运行的工具。";
        NO_REASON: "no reason recorded", "기록된 이유 없음", "未记录原因";
        SKIPPED: "{0} newer sweeps passed over", "건너뛴 더 새로운 스윕 {0}개", "被跳过的较新全量运行：{0} 次";
        TITLE: "Sample set", "샘플 세트", "样本集";
        TAG: "sample ranking", "샘플 순위", "样本排名";
        STAT_ROWS: "Rows", "행", "行数";
        STAT_DISTINCT: "Distinct functions", "서로 다른 함수", "不同函数数";
        STAT_BUILDS: "Builds", "빌드", "构建数";
        STAT_COMMON: "Scored by every tool", "모든 도구가 채점", "所有工具均已评分";
        TH_TOOL: "tool", "도구", "工具";
        TH_VERSION: "version", "버전", "版本";
        TH_FROM: "output from", "출력 출처", "输出来源";
        TH_SCORED: "scored / rows", "채점 / 행", "已评分 / 行数";
        TH_PERFECT: "perfect <span class=mute>[95% CI]</span>", "완전 일치 <span class=mute>[95% CI]</span>", "完全一致 <span class=mute>[95% CI]</span>";
        TH_MEAN: "mean GED <span class=mute>[95% CI]</span>", "평균 GED <span class=mute>[95% CI]</span>", "平均 GED <span class=mute>[95% CI]</span>";
        TH_MEDIAN: "median GED", "GED 중앙값", "GED 中位数";
        TH_COMMON: "mean GED on common rows", "공통 행의 평균 GED", "共同行上的平均 GED";
        RERUN_H: "Run on the sample", "샘플에서 실행", "在样本上运行";
        RERUN_P:
            "The tool was started by this workflow on the sample only: it was asked for \
    the sample's addresses (about 20 per binary). Ranked as on the leaderboard: by mean GED over the rows \
    each tool scored, lower first; ≈ marks a neighbour whose lower-to-upper bound range overlaps.",
            "이 워크플로가 샘플에서만 도구를 실행했습니다: 도구에는 \
    샘플의 주소(바이너리당 약 20개)만 요청했습니다. 순위는 리더보드와 같이 각 도구가 채점한 행의 평균 GED로 \
    매기며 낮을수록 앞섭니다. ≈는 하한–상한 범위가 겹치는 이웃 순위가 있다는 표시입니다.",
            "该工具由本工作流仅在样本上启动：只向它请求了\
    样本中的地址（每个二进制文件约 20 个）。排名与排行榜相同：按各工具已评分行上的平均 GED，\
    越低越靠前；≈ 表示与相邻名次的下界–上界范围重叠。";
        NO_RERUN: "No tool was run on the sample in this publication.", "이번 게시에서는 샘플에서 실행한 도구가 없습니다.", "本次发布中没有在样本上运行任何工具。";
        RESCORED_H: "Rescored from sweep outputs", "스윕 출력을 다시 채점", "基于全量运行输出重新评分";
        RESCORED_P:
            "<p><b>Not like for like with the table above, and not ranked.</b> These tools were not run on the sample.</p><ul>\
    <li>Their outputs for the sample's binaries come from a full-M1 sweep, whose jobs asked for every selected function of the binary (up to 300), \
    not the sample's ~20 addresses; a tool's output for one function can depend on which others were requested.</li>\
    <li>Only the scoring was redone, by the scorer shown below, so every row on this page has one scorer.</li>\
    <li>The date is that of the sweep's evaluate run; the run's own provenance.json says when a job took an output from an earlier run.</li></ul>",
            "<p><b>위 표와 같은 조건이 아니며 순위에 넣지 않습니다.</b> 이 도구들은 샘플에서 실행하지 않았습니다.</p><ul>\
    <li>샘플 바이너리에 대한 출력은 M1 전체 스윕에서 가져왔으며, 그 작업은 샘플의 약 20개 주소가 아니라 바이너리에서 선택된 모든 함수(최대 300개)를 요청했습니다. \
    한 함수에 대한 도구의 출력은 함께 요청한 다른 함수에 따라 달라질 수 있습니다.</li>\
    <li>채점만 다시 했으며, 아래에 표시한 채점기가 했으므로 이 페이지의 모든 행은 하나의 채점기를 갖습니다.</li>\
    <li>날짜는 스윕의 evaluate 실행 날짜입니다. 어떤 작업이 이전 실행의 출력을 가져왔는지는 그 실행의 provenance.json에 있습니다.</li></ul>",
            "<p><b>与上表不是同等条件，不参与排名。</b>这些工具没有在样本上运行。</p><ul>\
    <li>它们对样本二进制文件的输出来自一次完整的 M1 全量运行，其作业请求的是二进制文件中所有入选函数（最多 300 个），\
    而不是样本的约 20 个地址；工具对某个函数的输出可能取决于同时请求了哪些其他函数。</li>\
    <li>只重新做了评分，由下方所示的评分器完成，因此本页每一行都只有一个评分器。</li>\
    <li>日期是该全量运行中 evaluate 运行的日期；作业何时从更早的运行中取用输出，见该运行自己的 provenance.json。</li></ul>";
        METRICS_H: "Every metric", "모든 지표", "全部指标";
        METRICS_P:
            "Every metric FreshBench scores, over the same {0} rows, with the leaderboard's definitions \
    and denominators: a rate is over all rows, and a row without evidence for a metric (no output, no line \
    mappings, no type evidence) is not perfect. Tools are in the leaderboard's order for this table (perfect rate). \
    Recompilation is not measured on the sample yet, so its columns read <code>-</code>.",
            "FreshBench가 채점하는 모든 지표를 같은 {0}개 행에서, 리더보드와 같은 정의와 분모로 보여 줍니다. \
    비율의 분모는 모든 행이며, 어떤 지표의 증거가 없는 행(출력 없음, 줄 매핑 없음, 타입 증거 없음)은 \
    완전 일치가 아닙니다. 도구 순서는 리더보드의 이 표와 같습니다(완전 일치율순). \
    재컴파일은 아직 샘플에서 측정하지 않으므로 해당 열은 <code>-</code>입니다.",
            "FreshBench 评分的全部指标，基于同样的 {0} 行，采用与排行榜相同的定义和分母：\
    比率的分母是全部行，缺少某项指标证据的行（无输出、无行映射、无类型证据）不算完全一致。\
    工具顺序与排行榜中此表相同（按完全一致率）。重新编译尚未在样本上测量，因此相应列为 <code>-</code>。";
        METRICS_P_RECOMPILE:
            "Every metric FreshBench scores, over the same {0} rows, with the leaderboard's definitions \
    and denominators: a rate is over all rows, and a row without evidence for a metric (no output, no line \
    mappings, no type evidence) is not perfect. Tools are in the leaderboard's order for this table (perfect rate). \
    Recompilation: each output compiled exactly as printed by the build image's compiler for its build, and \
    compared instruction by instruction with the original.",
            "FreshBench가 채점하는 모든 지표를 같은 {0}개 행에서, 리더보드와 같은 정의와 분모로 보여 줍니다. \
    비율의 분모는 모든 행이며, 어떤 지표의 증거가 없는 행(출력 없음, 줄 매핑 없음, 타입 증거 없음)은 \
    완전 일치가 아닙니다. 도구 순서는 리더보드의 이 표와 같습니다(완전 일치율순). \
    재컴파일: 각 출력을 출력된 그대로 빌드 이미지의 해당 빌드 컴파일러로 컴파일하고, 원본과 명령어 단위로 비교했습니다.",
            "FreshBench 评分的全部指标，基于同样的 {0} 行，采用与排行榜相同的定义和分母：\
    比率的分母是全部行，缺少某项指标证据的行（无输出、无行映射、无类型证据）不算完全一致。\
    工具顺序与排行榜中此表相同（按完全一致率）。重新编译：每个输出按原样由构建镜像中对应构建的编译器编译，并与原始代码逐条指令比较。";
        NOT_MEASURED:
            "Not measured in this run.",
            "이번 실행에서는 측정하지 않았습니다.",
            "本次运行未测量。";
        COST_H: "Cost", "실행 비용", "开销";
        COST_P:
            "What each run cost, measured by the run itself (CPU time and peak memory of the tool's process tree), \
    per track, in alphabetical order. The sample asks for about 20 functions per binary, while a sweep asks for up \
    to 300, so the cost per function is not comparable with the leaderboard's.",
            "각 실행이 쓴 비용을 실행 스스로 잰 값(도구 프로세스 트리의 CPU 시간과 최대 메모리)이며, \
    트랙별·알파벳순입니다. 샘플은 바이너리당 약 20개 함수를 요청하고 스윕은 최대 300개를 요청하므로, \
    함수당 비용은 리더보드와 비교할 수 없습니다.",
            "每次运行的开销，由运行本身测量（工具进程树的 CPU 时间和峰值内存），按赛道、按字母顺序排列。\
    样本每个二进制文件请求约 20 个函数，而全量运行最多请求 300 个，因此每个函数的开销不能与排行榜比较。";
        TH_BINARIES: "binaries", "바이너리", "二进制文件";
        TH_FUNCTIONS: "functions", "함수", "函数";
        TH_CPU_MS_FN: "CPU ms / function", "함수당 CPU ms", "每函数 CPU 毫秒";
        TH_MEDIAN_CPU_BIN: "median CPU s / binary", "바이너리당 CPU 초 중앙값", "每二进制文件 CPU 秒中位数";
        TH_MAX_CPU_BIN: "max CPU s / binary", "바이너리당 최대 CPU 초", "每二进制文件最大 CPU 秒";
        TH_MEDIAN_RSS: "median RSS MB", "RSS 중앙값 MB", "RSS 中位数 MB";
        TH_MAX_RSS: "max RSS MB", "최대 RSS MB", "最大 RSS MB";
        TH_FAILED_CALLS: "failed calls", "실패한 호출", "失败的调用";
        TH_RUNS: "runs", "실행", "运行";
        TH_FAILED_RUNS: "failed runs", "실패한 실행", "失败的运行";
        R5_H: "Robustness and cost per run (R5)", "실행별 견고성과 비용 (R5)", "每次运行的稳健性与开销（R5）";
        R5_P:
            "One run per tool, binary and mode (decompile, boundaries as built, boundaries without unwind tables), \
    its status from the run's own result; a run killed at the memory cap or past its deadline counts against the tool. \
    Alphabetical, not a ranking. Track scorer <code>{0}</code>.",
            "도구·바이너리·모드(디컴파일, 빌드된 그대로의 경계, 언와인드 테이블 없는 경계)마다 실행 하나이며, \
    상태는 실행 자신의 결과에서 옵니다. 메모리 상한에 걸려 종료되거나 기한을 넘긴 실행은 도구의 실패로 셉니다. \
    알파벳순이며 순위가 아닙니다. 트랙 채점기 <code>{0}</code>.",
            "每个工具、二进制文件和模式（反编译、按构建原样的边界、去除展开表的边界）各一次运行，\
    其状态来自运行本身的结果；因内存上限被终止或超过期限的运行计为工具的失败。\
    按字母顺序，不是排名。赛道评分器 <code>{0}</code>。";
        R5_REFUSED:
            "Not shown: {0}",
            "표시하지 않음: {0}",
            "未显示：{0}";
        BOUND_SCOPE:
            "This track runs the tools a sweep runs it with: a tool the registry keeps off sweeps \
    (<code>\"sweep\": false</code>) is not run here, whatever this run named.",
            "이 트랙은 스윕이 이 트랙에 쓰는 도구만 실행합니다. 레지스트리가 스윕에서 뺀 도구\
    (<code>\"sweep\": false</code>)는 이번 실행이 무엇을 지정했든 여기서 실행하지 않습니다.",
            "本赛道只运行全量运行在本赛道使用的工具：注册表排除在全量运行之外的工具\
    （<code>\"sweep\": false</code>）不论本次运行指定了什么，都不在此运行。";
        CAPABILITY_H: "Analysis tracks each tool declares", "도구별로 선언한 분석 트랙", "各工具声明的分析赛道";
        CAPABILITY_P:
            "From the tool registry (<code>ci/tools.json</code>). FreshBench does not score these tracks yet: \
    their truth packs and scorers do not exist, so no tool has a result in them.",
            "도구 레지스트리(<code>ci/tools.json</code>)에서 가져왔습니다. FreshBench는 아직 이 트랙들을 채점하지 않습니다. \
    정답 데이터와 채점기가 없으므로 어떤 도구도 결과가 없습니다.",
            "来自工具注册表（<code>ci/tools.json</code>）。FreshBench 尚未为这些赛道评分：\
    它们的真值包和评分器尚不存在，因此没有任何工具在其中有结果。";
        BREAKDOWNS_H: "Perfect rate by group", "그룹별 완전 일치율", "按分组的完全一致率";
        NOT_RUN:
            "Registered tools this run did not start: {0}.",
            "이번 실행에서 실행하지 않은 등록된 도구: {0}.",
            "本次运行未启动的已注册工具：{0}。";
        NOT_RUN_SAMPLE_FALSE:
            "left out of the sample's default tool list by the registry (<code>\"sample\": false</code>), \
    not a result of the tool",
            "레지스트리가 샘플 기본 도구 목록에서 뺐음(<code>\"sample\": false</code>), 도구의 결과가 아님",
            "注册表将其排除在样本默认工具列表之外（<code>\"sample\": false</code>），并非该工具的结果";
        NOT_RUN_NOT_NAMED:
            "not named in this run's tool list",
            "이번 실행의 도구 목록에 없음",
            "未列在本次运行的工具列表中";
        NO_IMPORTED: "No sweep outputs were imported in this publication.", "이번 게시에서는 가져온 스윕 출력이 없습니다.", "本次发布没有导入任何全量运行输出。";
        WHY: "Why: {0}.", "이유: {0}.", "原因：{0}。";
        INTERVALS:
            "Intervals are 95% percentile bootstrap intervals that resample unique functions ({0} clusters), as on the leaderboard (<a href=\"https://github.com/fission-systems/freshbench/issues/84\">#84</a>). \
    They describe the sample's {1} rows, not M1. Scorer <code>{2}</code>.",
            "구간은 리더보드와 같이 고유 함수를 재표본 추출한 95% 백분위수 부트스트랩 구간입니다(군집 {0}개, <a href=\"https://github.com/fission-systems/freshbench/issues/84\">#84</a>). \
    이 구간은 M1이 아니라 샘플의 {1}개 행을 설명합니다. 채점기 <code>{2}</code>.",
            "区间是对唯一函数重抽样得到的 95% 百分位自助法区间（{0} 个聚类），与排行榜相同（<a href=\"https://github.com/fission-systems/freshbench/issues/84\">#84</a>）。\
    它们描述的是样本的 {1} 行，而不是 M1。评分器 <code>{2}</code>。";
        BIASES_H: "What the sample is biased towards", "샘플의 편향", "样本的偏向";
        BIASES_P:
            "<p>Quotas per source size band and the choice of each build's largest binary \
    (at least 60 selected functions) make the sample harder and larger than M1.</p><ul>\
    <li>Its perfect rate and mean distance are not M1's: never read them as an estimate of M1.</li>\
    <li>Compare tools on the same rows, or one tool against its own earlier run.</li>\
    <li>The README states M1's band shares next to the sample's and the other biases (large programs, absent projects, few rows per binary): \
    <a href=\"{0}\">README, sample-set biases</a>.</li></ul>",
            "<p>소스 크기 구간별 할당량과 각 빌드에서 가장 큰 바이너리(선택된 함수 60개 이상)를 고르는 방식 때문에 \
    샘플은 M1보다 어렵고 큽니다.</p><ul>\
    <li>샘플의 완전 일치율과 평균 거리는 M1의 값이 아닙니다: 결코 M1의 추정치로 읽지 마십시오.</li>\
    <li>도구는 같은 행에서 비교하거나 한 도구를 자신의 이전 실행과 비교하십시오.</li>\
    <li>README에는 M1의 구간별 비율과 샘플의 비율, 그리고 다른 편향(큰 프로그램, 빠진 프로젝트, 바이너리당 적은 행 수)이 나와 있습니다: \
    <a href=\"{0}\">README, 샘플 세트의 편향</a>.</li></ul>",
            "<p>按源码规模区间的配额，以及每个构建选取最大二进制文件（至少 60 个入选函数）的做法，\
    使样本比 M1 更难、更大。</p><ul>\
    <li>它的完全一致率和平均距离不是 M1 的：绝不要把它们当作对 M1 的估计。</li>\
    <li>请在相同的行上比较工具，或将一个工具与它自己之前的运行比较。</li>\
    <li>README 列出了 M1 与样本各区间的占比以及其他偏差（大型程序、缺席的项目、每个二进制文件的行数少）：\
    <a href=\"{0}\">README，样本集的偏差</a>。</li></ul>";
        TH_BAND: "source CFG size band", "소스 CFG 크기 구간", "源码 CFG 规模区间";
        TH_SAMPLE_ROWS: "sample rows", "샘플 행", "样本行数";
        TH_SHARE: "share of the sample", "샘플 내 비율", "占样本的比例";
        P_RULE: "sample rule", "샘플 규칙", "样本规则";
        P_MANIFEST: "manifest sha256", "매니페스트 sha256", "清单 sha256";
        P_RUN: "sample run", "샘플 실행", "样本运行";
        P_COMMIT: "freshbench commit", "freshbench 커밋", "freshbench 提交";
        P_SCORER: "scorer", "채점기", "评分器";
        P_SWEEP: "sweep of the imported outputs", "가져온 출력의 스윕", "导入输出所属的全量运行";
        P_VERSIONS: "tools this run started, at their pinned versions (a tool the publication policy leaves out is in no table)", "이번 실행이 실행한 도구와 고정 버전(공개 정책이 뺀 도구는 어느 표에도 없음)", "本次运行启动的工具及其固定版本（公开政策排除的工具不出现在任何表中）";
        BACK: "\u{2190} Official leaderboard", "\u{2190} 공식 리더보드", "\u{2190} 官方排行榜";
        SUMMARY_RESCORED:
            "Rescored from an earlier sweep's outputs, not ranked: {0}.",
            "이전 스윕의 출력을 다시 채점했으며 순위에 넣지 않은 도구: {0}.",
            "根据先前扫描的输出重新评分、不参与排名的工具：{0}。";
        PAGE_SECTIONS: "Sections of this page", "이 페이지의 섹션", "本页各节";
        NOTATION_H: "How to read the table cells", "표 셀을 읽는 법", "如何阅读表格单元格";
        NOTATION:
            "Notation inside table cells is the same in every language, so the cells are identical across translations: \
    <code>workflow run</code> the workflow run that ran the tool on the sample; <code>sweep evaluate run</code> the sweep's evaluate run an output \
    came from; <code>outputs for</code> ... <code>of the</code> ... <code>sample binaries</code> for how many of the sample's binaries that sweep had \
    an output; <code>(artifact file date)</code> the date of the artifact file, given when the run's own date is unknown; <code>binaries</code>, \
    <code>projects</code>, <code>corpus</code> ... <code>at</code> the sample's size and the corpus revision; <code>partial</code> a count that holds \
    for the whole sample only; <code>none</code> no sweep was imported.",
            "표 셀 안의 표기는 번역과 관계없이 모든 언어에서 같으므로 셀 내용은 언어마다 동일합니다: \
    <code>workflow run</code> 샘플에서 도구를 실행한 워크플로 실행, <code>sweep evaluate run</code> 출력을 가져온 스윕의 evaluate \
    실행, <code>outputs for</code> ... <code>of the</code> ... <code>sample binaries</code> 그 스윕에 출력이 있던 샘플 바이너리의 \
    수, <code>(artifact file date)</code> 실행 자체의 날짜를 알 수 없을 때 대신 쓰는 아티팩트 파일의 날짜, <code>binaries</code>, \
    <code>projects</code>, <code>corpus</code> ... <code>at</code> 샘플의 크기와 코퍼스 리비전, <code>partial</code> 샘플 전체에서만 \
    성립하는 수, <code>none</code> 가져온 스윕 없음.",
            "表格单元格内的记号在所有语言中都相同，因此各译本的单元格内容完全一致：\
    <code>workflow run</code> 在样本上运行该工具的工作流运行；<code>sweep evaluate run</code> 输出所来自的全量运行中的 evaluate \
    运行；<code>outputs for</code> ... <code>of the</code> ... <code>sample binaries</code> 该全量运行对样本中多少个二进制文件\
    有输出；<code>(artifact file date)</code> 运行自身日期未知时给出的制品文件日期；<code>binaries</code>、\
    <code>projects</code>、<code>corpus</code> ... <code>at</code> 样本规模与语料库版本；<code>partial</code> 只对整个样本成立\
    的计数；<code>none</code> 没有导入任何全量运行。";
    }
}

/// The RE tool tracks page (`r5.rs`): the capability matrix and the R5
/// robustness and cost table (`docs/rfc-re-tool-tracks.md`).
pub mod tracks {
    use super::Text;
    texts! {
        NAV: "RE tool tracks", "RE 도구 트랙", "逆向工具赛道";
        TITLE: "RE tool tracks", "RE 도구 트랙", "逆向工具赛道";
        EYEBROW: "Research benchmark / RE tool tracks", "연구용 벤치마크 / RE 도구 트랙", "研究基准 / 逆向工具赛道";
        INTRO:
            "What a tool recovers beneath the decompiler, one track at a time. Each track has its own table; \
    tracks are never summed into a composite and never merged into the decompilation tables. \
    <a href=\"../index.html\">Decompilation leaderboard</a>.",
            "도구가 디컴파일러 아래에서 무엇을 복원하는지를 트랙별로 측정합니다. 트랙마다 자체 표가 있으며, \
    트랙들을 합산한 종합 점수는 없고 디컴파일 표와 합치지도 않습니다. \
    <a href=\"../index.html\">디컴파일 리더보드</a>.",
            "逐个赛道衡量工具在反编译器之下能还原什么。每个赛道有自己的表格；\
    各赛道从不相加成综合分数，也从不并入反编译表格。\
    <a href=\"../index.html\">反编译排行榜</a>。";
        MATRIX_H: "Capability matrix", "기능 매트릭스", "能力矩阵";
        MATRIX_P:
            "The tracks each tool declared in <code>ci/tools.json</code> before any result of the track existed. \
    A track a tool did not declare is <code>not_applicable</code> for it: shown as no export, outside that track's \
    denominator and never a failure. Tools are listed alphabetically; the matrix is not a ranking and counts nothing. \
    R5 needs no declaration: every tool that runs is in it.",
            "각 도구가 해당 트랙의 결과가 생기기 전에 <code>ci/tools.json</code>에 선언한 트랙입니다. \
    도구가 선언하지 않은 트랙은 그 도구에 대해 <code>not_applicable</code>입니다: 내보내기 없음으로 표시되고, \
    그 트랙의 분모에서 빠지며, 결코 실패로 세지 않습니다. 도구는 알파벳순으로 나열하며, 이 매트릭스는 순위가 아니고 아무것도 세지 않습니다. \
    R5는 선언이 필요 없습니다: 실행되는 모든 도구가 포함됩니다.",
            "每个工具在该赛道出现任何结果之前于 <code>ci/tools.json</code> 中声明的赛道。\
    工具未声明的赛道对它而言是 <code>not_applicable</code>：显示为无导出，不计入该赛道的分母，\
    也从不算作失败。工具按字母顺序排列；该矩阵不是排名，也不计数任何东西。\
    R5 无需声明：每个运行的工具都在其中。";
        TOOL: "tool", "도구", "工具";
        ROLE: "role", "역할", "角色";
        DECOMPILER: "decompiler", "디컴파일러", "反编译器";
        ANALYSIS_ONLY: "analysis only", "분석 전용", "仅分析";
        DECLARED: "declared", "선언함", "已声明";
        NO_EXPORT: "no export", "내보내기 없음", "无导出";
        APPLIES: "applies", "적용", "适用";
        R1: "R1 call graph", "R1 호출 그래프", "R1 调用图";
        R2: "R2 jump tables", "R2 점프 테이블", "R2 跳转表";
        R3: "R3 cross-references", "R3 교차 참조", "R3 交叉引用";
        R4: "R4 disassembly (pilot)", "R4 디스어셈블리 (파일럿)", "R4 反汇编（试点）";
        R5: "R5 robustness and cost", "R5 견고성과 비용", "R5 稳健性与开销";
        R5_H: "R5: robustness and cost", "R5: 견고성과 비용", "R5：稳健性与开销";
        R5_P:
            "One status per tool, binary and mode (<code>decompile</code>, and the boundary track's list mode \
    <code>boundaries as-built</code> and <code>boundaries no-unwind</code>): <code>ok</code>, or the tool's \
    failure under FreshBench's per-call and per-binary limits (<code>crash</code>, <code>timeout</code>, \
    <code>oom</code>, <code>no_output</code>, <code>malformed</code>: output of which the scorer read nothing as the function). \
    The failure rate is failed of measured binaries. <code>not_measured</code> (outside every rate) is a run with nothing to decide on: \
    no rows, no timing line, or output the scorer never parsed. A run the CI job's own deadline cut, output the harness \
    could not read, or a kill, a timeout or a crash after a kill beside other binaries that was never rerun alone is \
    <code>infrastructure_error</code>: FreshBench's, never the tool's, and while one exists these pages are not published. \
    A binary decompiled again alone after a kill or a timeout beside others has the solo run's result only. \
    Columns per architecture are failure rates. CPU time is user + system of the tool's whole process tree \
    (a solo rerun's first run included, as in the speed table); a failed list-mode run has no recorded cost and is counted as such.",
            "도구, 바이너리, 모드(<code>decompile</code>, 그리고 경계 트랙의 목록 모드인 \
    <code>boundaries as-built</code>와 <code>boundaries no-unwind</code>)마다 상태가 하나 있습니다: <code>ok</code>, 또는 \
    FreshBench의 호출당·바이너리당 제한 안에서 일어난 도구의 실패(<code>crash</code>, <code>timeout</code>, \
    <code>oom</code>, <code>no_output</code>, <code>malformed</code>: 출력은 있으나 채점기가 어느 것도 그 함수로 읽지 못함)입니다. \
    실패율은 측정된 바이너리 중 실패한 비율입니다. <code>not_measured</code>(모든 비율에서 제외)는 판단할 것이 없는 실행입니다: \
    행이 없거나, 타이밍 줄이 없거나, 채점기가 파싱하지 않은 출력. CI 작업 자체의 마감 시간에 잘린 실행, 하네스가 \
    읽지 못한 출력, 다른 바이너리와 함께 실행되다 강제 종료·시간 초과되거나 강제 종료 뒤 충돌하고 단독으로 다시 실행되지 않은 경우는 \
    <code>infrastructure_error</code>입니다: 도구가 아니라 FreshBench의 실패이며, 이것이 하나라도 있으면 이 페이지는 게시되지 않습니다. \
    다른 바이너리와 함께 실행되다 강제 종료나 시간 초과 후 단독으로 다시 디컴파일된 바이너리는 단독 실행의 결과만 가집니다. \
    아키텍처별 열은 실패율입니다. CPU 시간은 도구의 전체 프로세스 트리의 user + system 시간입니다 \
    (속도 표와 마찬가지로 단독 재실행의 첫 실행 포함). 실패한 목록 모드 실행은 기록된 비용이 없으며 그렇게 셉니다.",
            "每个工具、二进制文件和模式（<code>decompile</code>，以及边界赛道的列表模式 \
    <code>boundaries as-built</code> 和 <code>boundaries no-unwind</code>）各有一个状态：<code>ok</code>，或在 \
    FreshBench 的单次调用和单个二进制文件限制内发生的工具失败（<code>crash</code>、<code>timeout</code>、\
    <code>oom</code>、<code>no_output</code>、<code>malformed</code>：有输出但评分器没有把任何一处读作该函数）。\
    失败率是已测量二进制文件中失败的比例。<code>not_measured</code>（不计入任何比率）是没有可判定内容的运行：\
    没有结果行、没有计时行，或评分器从未解析的输出。被 CI 作业自身截止时间截断的运行、测试框架\
    无法读取的输出，或与其他二进制文件同时运行时被终止、超时或在终止后崩溃且从未单独重跑的情况，均为 \
    <code>infrastructure_error</code>：这是 FreshBench 的失败，从不算作工具的失败，只要存在此类情况，这些页面就不发布。\
    与其他二进制文件同时运行时被终止或超时、随后单独重新反编译的二进制文件，只采用单独运行的结果。\
    按架构的各列为失败率。CPU 时间是工具整个进程树的 user + system 时间\
    （与速度表相同，包含单独重跑之前的第一次运行）；失败的列表模式运行没有记录开销，按此计数。";
        R5_ORDER:
            "Order, fixed before any result (RFC D8): failure rate first, then median CPU seconds per binary, \
    each as shown; ties by name. Analysis-only tools are in the same table, marked, and never in the decompilation ranking.",
            "순서는 어떤 결과보다도 먼저 정해졌습니다(RFC D8): 표시된 값 기준으로 실패율이 먼저, 그다음 바이너리당 \
    CPU 초의 중앙값이며, 같으면 이름순입니다. 분석 전용 도구는 같은 표에 표시와 함께 들어가며, 디컴파일 순위에는 결코 들어가지 않습니다.",
            "顺序在任何结果出现之前即已固定（RFC D8）：按显示的数值，先比较失败率，再比较每个二进制文件 \
    CPU 秒数的中位数；相同时按名称排序。仅分析工具列在同一表格中并加以标注，从不进入反编译排名。";
        ENGINE_ONCE:
            "<code>{0}</code>: its list mode runs the engine of <code>{1}</code>, so that analysis is counted once, \
    under <code>{1}</code>'s own entry, and <code>{0}</code> has no list-mode row (RFC D12).",
            "<code>{0}</code>: 이 도구의 목록 모드는 <code>{1}</code>의 엔진을 실행하므로, 그 분석은 \
    <code>{1}</code> 자신의 항목 아래에서 한 번만 세며 <code>{0}</code>에는 목록 모드 행이 없습니다(RFC D12).",
            "<code>{0}</code>：其列表模式运行的是 <code>{1}</code> 的引擎，因此该分析只计一次，\
    计在 <code>{1}</code> 自己的条目之下，<code>{0}</code> 没有列表模式行（RFC D12）。";
        ENGINE_NO_RUNS:
            "<b>Partial.</b> <code>{0}</code> has no list-mode run yet: its row shows none, and no other entry's runs stand in for it.",
            "<b>부분 결과.</b> <code>{0}</code>에는 아직 목록 모드 실행이 없습니다: 그 행은 없음으로 표시되며, 다른 항목의 실행으로 대신하지 않습니다.",
            "<b>部分结果。</b><code>{0}</code> 尚无列表模式运行：其行显示为无，也不用其他条目的运行代替。";
        UNDER_ENGINE: "under {0}", "{0} 아래", "计在 {0} 之下";
        NO_RUNS: "no runs yet", "아직 실행 없음", "尚无运行";
        NO_COST: "runs without cost", "비용 없는 실행", "无开销记录的运行";
        NOT_CHARGED:
            "{0} runs are not charged to the tool: first runs beside other binaries that a solo rerun replaced (<code>not_charged</code> and <code>solo_reruns</code> in <a href=\"{1}\">r5.json</a>).",
            "실행 {0}개는 도구의 책임으로 세지 않습니다: 다른 바이너리와 함께 실행된 첫 실행을 단독 재실행이 대신한 경우입니다(<a href=\"{1}\">r5.json</a>의 <code>not_charged</code>와 <code>solo_reruns</code>).",
            "{0} 次运行不计入工具的失败：与其他二进制文件同时运行、随后被单独重跑取代的第一次运行（见 <a href=\"{1}\">r5.json</a> 中的 <code>not_charged</code> 和 <code>solo_reruns</code>）。";
        PARTIAL:
            "<b>Partial.</b> {0} binary runs have no result to read (<code>not_measured</code>) and are outside every rate.",
            "<b>부분 결과.</b> 바이너리 실행 {0}개는 읽을 결과가 없어(<code>not_measured</code>) 모든 비율에서 빠집니다.",
            "<b>部分结果。</b>{0} 次二进制文件运行没有可读取的结果（<code>not_measured</code>），不计入任何比率。";
        MODE: "mode", "모드", "模式";
        FAILURE_RATE: "failure rate", "실패율", "失败率";
        MEDIAN_CPU: "median CPU s / binary", "CPU 중앙값 s / 바이너리", "CPU 中位数 s / 二进制文件";
        MAX_CPU: "max CPU s / binary", "CPU 최댓값 s / 바이너리", "CPU 最大值 s / 二进制文件";
        SIZE_H: "Cost by binary size", "바이너리 크기별 비용", "按二进制文件大小的开销";
        SIZE_P:
            "A binary's size is the number of functions in its unstripped truth (the boundary track's), the same for \
    every tool; <code>unknown</code> without a boundary row. Each cell: median / max CPU seconds per binary over the runs \
    with a recorded cost, their count, and <code>+n no cost</code> for runs without one. \
    Wall time and peak memory are in <a href=\"{0}\">r5.json</a>.",
            "바이너리의 크기는 스트립되지 않은 정답(경계 트랙의 것)에 있는 함수의 수이며, 모든 도구에 \
    같습니다. 경계 행이 없으면 <code>unknown</code>입니다. 각 칸: 비용이 기록된 실행에 대한 바이너리당 CPU 초의 중앙값 / 최댓값, \
    그 수, 그리고 비용이 없는 실행은 <code>+n no cost</code>. \
    실제 경과 시간과 최대 메모리는 <a href=\"{0}\">r5.json</a>에 있습니다.",
            "二进制文件的大小是其未剥离真值（边界赛道的真值）中的函数数量，对每个工具\
    都相同；没有边界行时为 <code>unknown</code>。每个单元格：有开销记录的运行中每个二进制文件 CPU 秒数的中位数 / 最大值、\
    其数量，以及无开销记录的运行 <code>+n no cost</code>。\
    挂钟时间和峰值内存见 <a href=\"{0}\">r5.json</a>。";
        FOOTER:
            "Generated by <code>freshbench report --tracks</code> from timing lines, boundary rows and result rows. \
    Track scorer id <code>{0}</code>.",
            "<code>freshbench report --tracks</code>가 타이밍 줄, 경계 행, 결과 행으로부터 생성했습니다. \
    트랙 채점기 ID <code>{0}</code>.",
            "由 <code>freshbench report --tracks</code> 根据计时行、边界行和结果行生成。\
    赛道评分器 ID <code>{0}</code>。";
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn all() -> impl Iterator<Item = &'static Text> {
        common::ALL
            .iter()
            .chain(report::ALL)
            .chain(glance::ALL)
            .chain(sample::ALL)
            .chain(tracks::ALL)
    }

    fn placeholders(s: &str) -> Vec<usize> {
        let mut v = Vec::new();
        let mut rest = s;
        while let Some(i) = rest.find('{') {
            let tail = &rest[i + 1..];
            if let Some(n) = tail.find('}').and_then(|c| tail[..c].parse::<usize>().ok()) {
                v.push(n);
            }
            rest = tail;
        }
        v.sort();
        v.dedup();
        v
    }

    /// Every tag with its attributes, and the text of every `<code>` span:
    /// markup and code a translation must keep.
    fn markup(s: &str) -> BTreeMap<String, usize> {
        let mut m = BTreeMap::new();
        let mut rest = s;
        while let Some(i) = rest.find('<') {
            let tail = &rest[i..];
            let Some(j) = tail.find('>') else { break };
            *m.entry(tail[..=j].to_string()).or_default() += 1;
            if tail.starts_with("<code>") {
                if let Some(k) = tail.find("</code>") {
                    *m.entry(format!("code:{}", &tail[6..k])).or_default() += 1;
                }
            }
            rest = &tail[j + 1..];
        }
        m
    }

    #[test]
    fn every_string_is_translated_with_the_same_placeholders_and_markup() {
        let mut keys = std::collections::BTreeSet::new();
        for t in all() {
            for l in Lang::ALL {
                assert!(!t.get(l).trim().is_empty(), "{} has no {:?} text", t.key, l);
            }
            let p = placeholders(t.en);
            assert_eq!(
                p,
                (0..p.len()).collect::<Vec<_>>(),
                "{}: placeholders must be {{0}}..{{n}}",
                t.key
            );
            for l in [Lang::Ko, Lang::Zh] {
                assert_eq!(placeholders(t.get(l)), p, "{} {:?}: placeholders", t.key, l);
                assert_eq!(markup(t.get(l)), markup(t.en), "{} {:?}: markup", t.key, l);
            }
        }
        // keys are unique within a group (the macro makes them constants);
        // across groups a key names a different string, so count them all
        for t in all() {
            keys.insert(t.key);
        }
        assert!(all().count() > 150 && keys.len() > 140);
    }

    #[test]
    fn policy_words_keep_their_force() {
        // the sample's ranking is the sample's: "not M1's ranking" must say
        // "not" in every language, never soften to "preliminary" or similar
        for (l, word) in [
            (Lang::Ko, "M1의 순위가 아닙니다"),
            (Lang::Zh, "不是 M1 的排名"),
        ] {
            assert!(sample::BANNER.get(l).contains(word));
        }
        // the sample page's status line and callout say it is not M1's, nor
        // the leaderboard, and that rescored tools are not ranked
        assert!(sample::STATUS.get(Lang::Ko).contains("M1의 수치가 아님"));
        assert!(sample::STATUS.get(Lang::Zh).contains("不是 M1 的"));
        assert!(sample::INTRO.get(Lang::Ko).contains("리더보드가 아닙니다"));
        assert!(sample::INTRO.get(Lang::Zh).contains("不是排行榜"));
        assert!(sample::RESCORED_P
            .get(Lang::Ko)
            .contains("순위에 넣지 않습니다"));
        assert!(sample::RESCORED_P.get(Lang::Zh).contains("不参与排名"));
        assert!(report::METHOD_BODY
            .get(Lang::Ko)
            .contains("정확성은 측정하지 않습니다"));
        assert!(report::METHOD_BODY.get(Lang::Zh).contains("不衡量正确性"));
        // the capability matrix is no ranking, and FreshBench's failure is never the tool's
        assert!(tracks::MATRIX_P.get(Lang::Ko).contains("순위가 아니고"));
        assert!(tracks::MATRIX_P.get(Lang::Zh).contains("不是排名"));
        assert!(tracks::R5_P
            .get(Lang::Ko)
            .contains("도구가 아니라 FreshBench의 실패"));
        assert!(tracks::R5_P.get(Lang::Zh).contains("从不算作工具的失败"));
    }

    #[test]
    fn fill_replaces_only_the_given_placeholders() {
        let t = Text {
            key: "T",
            en: "{0} of {1} {2} {x}",
            ko: "",
            zh: "",
        };
        assert_eq!(t.fill(Lang::En, &["a", "b"]), "a of b {2} {x}");
    }

    #[test]
    fn links_between_languages_stay_inside_the_site() {
        let en = Place::new(Lang::En, "");
        assert_eq!(en.href(Lang::Ko, "index.html"), "ko/index.html");
        assert_eq!(en.data("summary.json"), "summary.json");
        let ko = Place::new(Lang::Ko, "dedup");
        assert_eq!(ko.href(Lang::En, "index.html"), "../../dedup/index.html");
        assert_eq!(
            ko.href(Lang::Zh, "gaps-a.html"),
            "../../zh/dedup/gaps-a.html"
        );
        assert_eq!(ko.data("summary.json"), "../../dedup/summary.json");
        let zh = Place::new(Lang::Zh, "sample");
        assert_eq!(zh.data("results.json"), "../../sample/results.json");
        let s = zh.switcher("index.html");
        assert!(s.contains("<a href=\"../../sample/index.html\" hreflang=en lang=en>English</a>"));
        assert!(s.contains("hreflang=zh-Hans lang=zh-Hans aria-current=page>简体中文</a>"));
        assert!(Place::english().switcher("index.html").is_empty());
        assert!(Place::english().alternates("index.html").is_empty());
    }
}
