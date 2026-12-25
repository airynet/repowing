use super::syntax::{
    Format::{self, *},
    LIMIT, check,
};

#[test]
fn formats_follow_project_conventions() {
    for (path, format) in [
        ("data.JSON", Json),
        ("settings.jsonc", Jsonc),
        ("tsconfig.json", Jsonc),
        ("src/jsconfig.test.json", Jsonc),
        ("a/tsconfig.prod.esm.json", Jsonc),
        (r"D:\repo\.VSCODE\settings.json", Jsonc),
        ("dev.code-workspace", Jsonc),
        ("other/settings.json", Json),
        ("tsconfigx.json", Json),
        ("ci/a.YML", Yaml),
        ("compose.yaml", Yaml),
        ("Cargo.toml", Toml),
        ("app.XML", Xml),
        ("Project.csproj", Xml),
        ("picture.svg", Xml),
        ("app.xaml", Xml),
    ] {
        assert_eq!(Format::for_file(path), Some(format), "{path}");
    }
    for path in [
        "index.html",
        "app.json.bak",
        "notes.txt",
        "Cargo.lock",
        ".env",
    ] {
        assert_eq!(Format::for_file(path), None, "{path}");
    }
}

fn matches_issue(format: Format, source: &str, token: &str, message: &str) {
    let issues = check(format, source).unwrap();
    let issue = issues
        .first()
        .unwrap_or_else(|| panic!("expected issue for {source:?}"));
    assert_eq!(&source[issue.range.clone()], token, "{source:?} {issue:?}");
    assert!(issue.message.contains(message), "{source:?} {issue:?}");
}

#[test]
fn strict_json_and_jsonc_report_multiple_errors_with_byte_ranges() {
    let sample = "// 配置\n{\"n\": [1,],}";
    assert!(check(Jsonc, sample).unwrap().is_empty());
    let issues = check(Json, sample).unwrap();
    assert_eq!(
        issues
            .iter()
            .map(|i| i.message.as_str())
            .collect::<Vec<_>>(),
        ["JSON 不允许注释", "JSON 不允许尾逗号", "JSON 不允许尾逗号"]
    );
    matches_issue(Jsonc, r#"{"n":}"#, "}", "缺少值");
    matches_issue(Json, r#"{"n":1,}"#, ",", "尾逗号");
    matches_issue(Json, "[1,2", "", "缺少右方括号");
    let source = "\u{feff}{\"图标\":\"😀\"\n \"b\":1 \"c\":2}";
    let issues = check(Json, source).unwrap();
    assert_eq!(
        issues
            .iter()
            .map(|i| &source[i.range.clone()])
            .collect::<Vec<_>>(),
        ["\"b\"", "\"c\""]
    );
    assert!(issues.iter().all(|i| i.message == "缺少逗号"));
    for invalid in [
        r#"{"n":NaN}"#,
        "{a: 1}",
        "[,]",
        "01",
        r#""\q""#,
        "1e",
        "\"x\ny\"",
        "true false",
        "/*",
    ] {
        assert!(!check(Jsonc, invalid).unwrap().is_empty(), "{invalid}");
    }
    assert_eq!(
        check(Json, &format!("[{}]", "1 ".repeat(200)))
            .unwrap()
            .len(),
        LIMIT + 1
    );
    assert_eq!(
        check(Json, &format!("[{}]", "1 ".repeat(101)))
            .unwrap()
            .len(),
        LIMIT
    );
    assert!(
        check(
            Json,
            &format!("{}0{}", "[".repeat(16_384), "]".repeat(16_384))
        )
        .unwrap()
        .is_empty()
    );
}

#[test]
fn yaml_documents_aliases_duplicate_keys_and_indentation() {
    for source in [
        "a: &a [1, 2]\nb: *a\n---\na: 2",
        "a: {b: 1}\nb:\n  b: 2",
        "a: [1, {b: 2}]\nb: 2",
        "1: number\n\"1\": string\ntrue: bool\n\"true\": string",
        "!!str 1: string\n1: number",
    ] {
        assert!(check(Yaml, source).unwrap().is_empty(), "{source}");
    }
    matches_issue(Yaml, "a: 1\na: 2", "a", "重复");
    matches_issue(Yaml, "True: x\ntrue: y", "true", "重复");
    matches_issue(Yaml, "1.0: x\n1: y", "1", "重复");
    let source = "a: 1\n---\n图标: 😀\n名称: A\n名称: B";
    let issues = check(Yaml, source).unwrap();
    assert_eq!(issues[0].range.start, source.rfind("名称").unwrap());
    matches_issue(Yaml, "x:\n\tvalue: 4", "\t", "制表符");
    matches_issue(Yaml, "a: 1\n---\nb: [1,", "", "");
}

#[test]
fn yaml_numeric_keys_and_explicit_tags_follow_the_core_schema() {
    for (key, duplicate) in [
        ("0x10", "16"),
        ("0o10", "8"),
        ("0x10000000000000801", "18446744073709555712"),
        ("0x10000000000000800", "18446744073709551616"),
        ("01", "1"),
        ("-0.0", "+0"),
        ("+.Inf", ".inf"),
        ("1e999", ".INF"),
        ("!!int \"0x10\"", "16"),
        ("!!float \"1.0\"", "1"),
        ("!!bool 'TRUE'", "true"),
        ("!!null '~'", "null"),
    ] {
        let source = format!("{key}: a\n{duplicate}: b");
        matches_issue(Yaml, &source, duplicate, "重复");
    }
    assert_eq!(
        check(Yaml, "!custom true: a\n\"true\": b").unwrap().len(),
        1
    );
    for source in [
        "0X10: a\n16: b",
        "1_0: a\n10: b",
        "0x_FF: a\n255: b",
        "-0o10: a\n-8: b",
        "inf: a\n.inf: b",
        ".nan: a\n.nan: b\n.NaN: c",
        "!!int true: a\ntrue: b",
        "!!float 1: a\n1: b",
        "!!bool 1: a\n1: b",
        "!!str true: a\ntrue: b",
        "!custom 1: a\n1: b",
    ] {
        assert!(check(Yaml, source).unwrap().is_empty(), "{source}");
    }
}

#[test]
fn yaml_collection_and_alias_keys_leave_each_mapping_independent() {
    for source in [
        "? [a, b]\n: one\n? [a, b]\n: two",
        "? {a: 1, b: two}\n: value\n? {a: 1, b: two}\n: repeat",
        "a: &a hello\n? *a\n: one\n? *a\n: two",
        "? [a, {a: 1}]\n: a\na: 2\n---\na: 3",
    ] {
        assert!(check(Yaml, source).unwrap().is_empty(), "{source}");
    }
    let source = "? {a: 1, a: 2}\n: first\n? [k, v]\n: next\n名称: x\n名称: y";
    let issues = check(Yaml, source).unwrap();
    assert_eq!(issues.len(), 2);
    assert_eq!(issues[0].range.start, source.find("a: 2").unwrap());
    assert_eq!(issues[1].range.start, source.rfind("名称").unwrap());
}

#[test]
fn toml_and_xml_positions_and_empty_documents() {
    assert!(
        check(Toml, "[demo]\nx = 9223372036854775807")
            .unwrap()
            .is_empty()
    );
    matches_issue(Toml, "[demo]\na = ", "", "缺少值");
    matches_issue(Toml, "[a]\na = 1\na = 2", "a", "重复");
    matches_issue(Toml, "[demo", "", "表头");
    matches_issue(Toml, "x = 01", "0", "前导零");
    matches_issue(Toml, "x = [1, 2", "", "数组");
    matches_issue(Toml, "x = \"未完成", "", "字符串未闭合");
    matches_issue(Toml, "x = 2024-12-99", "2024-12-99", "日期");
    assert!(
        check(
            Xml,
            "\u{feff}<?xml version=\"1.0\"?><a xmlns:t=\"urn:test\"><t:b>内容</t:b></a>"
        )
        .unwrap()
        .is_empty()
    );
    matches_issue(Xml, "<a>\n  <b></a>", "</a>", "不匹配");
    matches_issue(Xml, "<a x=b/>", "b", "引号");
    matches_issue(Xml, "<a>", "", "标签 <a> 未闭合");
    matches_issue(
        Xml,
        "<a><子节点><!-- example -->",
        "",
        "标签 <子节点> 未闭合",
    );
    matches_issue(Xml, "<a>中文😀</b>", "</b>", "不匹配");
    matches_issue(Xml, "<a x/>", "/", "属性缺少值");
    matches_issue(Xml, "<a x='b'y='q'/>", "y", "属性之间需要空格");
    assert!(
        check(Xml, "<a:tag/>").unwrap()[0]
            .message
            .contains("命名空间")
    );
    for format in [Json, Jsonc, Yaml, Toml, Xml] {
        assert_eq!(
            check(format, "").unwrap().is_empty(),
            matches!(format, Yaml | Toml)
        );
    }
}

#[test]
fn xml_doctype_does_not_disable_body_checks_or_expand_entities() {
    for source in [
        "<!DOCTYPE svg SYSTEM 'example'><svg/>",
        "<!DOCTYPE svg PUBLIC 'id' 'https://example.invalid/x>y'><svg>&amp;</svg>",
        "<!DOCTYPE a [<!-- ]> --><?test ]> ?><!ENTITY x 'x]>y'>]><a/>",
        "<!-- <!DOCTYPE fake> --><a><![CDATA[<!DOCTYPE b>]]></a>",
    ] {
        assert!(check(Xml, source).unwrap().is_empty(), "{source}");
    }
    for declaration in ["'example'", "SYSTEM 'file:///not-read.xml'", "'&x;&x;'"] {
        let source = format!("<!DOCTYPE a [<!ENTITY x {declaration}>]><a>&x;</a>");
        let issues = check(Xml, &source).unwrap();
        assert_eq!(issues.len(), 1);
        assert!(issues[0].message.contains("未定义的实体"));
        assert_eq!(issues[0].range.start, source.rfind("&x;").unwrap());
    }
    matches_issue(Xml, "<!DOCTYPE a><a><b>", "", "标签 <b> 未闭合");
    matches_issue(
        Xml,
        "\u{feff}<?xml version='1.0'?>\n<!-- <!DOCTYPE fake> --><?p <!DOCTYPE ?>\n<!DOCTYPE 根 [\n<!ENTITY x '😀]>值'>]><根>😀</错>",
        "</错>",
        "不匹配",
    );
    matches_issue(Xml, "<!DOCTYPE a [<!ELEMENT a ANY>", "", "未完整结束");
    matches_issue(Xml, "<!DOCTYPE a><!DOCTYPE a><a/>", "<!DOCTYPE", "重复");
    assert!(!check(Xml, "<a><!DOCTYPE a></a>").unwrap().is_empty());
}

#[test]
fn editor_reports_stop_at_the_limit_and_keep_eof_ranges() {
    use gpui_kit::base::input::Rope;
    for count in [LIMIT, LIMIT + 1] {
        let draft = format!("[{}]", "1 ".repeat(count + 1));
        let report = super::inspect(Json, &Rope::from(draft.as_str())).unwrap();
        assert_eq!(report.problems.len(), LIMIT);
        assert_eq!(report.truncated, count > LIMIT);
    }
    let draft = "[\"设置😀\"\n";
    let report = super::inspect(Json, &Rope::from(draft)).unwrap();
    assert_eq!(report.problems[0].selection, draft.len()..draft.len());
    assert_eq!(
        report.problems[0].marker.message,
        "第 2 行，第 1 列 · 缺少右方括号 ]"
    );
}
