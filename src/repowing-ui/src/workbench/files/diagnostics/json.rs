use super::syntax::Issues;
use jsonc_parser::{
    ParseStringErrorKind, Scanner, ScannerOptions, errors::ParseErrorKind, tokens::Token,
};

#[derive(Clone, Copy, PartialEq)]
enum Container {
    Root,
    Object,
    Array,
}

#[derive(Clone, Copy, PartialEq)]
enum Expect {
    Key,
    Colon,
    Value,
    Separator,
}

impl Container {
    fn first(self) -> Expect {
        if self == Self::Object {
            Expect::Key
        } else {
            Expect::Value
        }
    }

    fn missing_end(self) -> &'static str {
        match self {
            Self::Object => "缺少右花括号 }",
            Self::Array => "缺少右方括号 ]",
            Self::Root => "缺少值",
        }
    }
}

fn lexical_error(error: &ParseErrorKind) -> &'static str {
    use ParseErrorKind as E;
    use ParseStringErrorKind as S;
    match error {
        E::UnterminatedCommentBlock => "注释未闭合",
        E::String(S::UnterminatedStringLiteral) => "字符串未闭合",
        E::String(S::InvalidUnicodeEscapeSequence(_) | S::ExpectedFourHexDigits) => {
            "无效的 Unicode 转义"
        }
        E::String(_) => "无效的转义字符",
        E::ExpectedDigit
        | E::ExpectedDigitFollowingNegativeSign
        | E::ExpectedPlusMinusOrDigitInNumberLiteral => "数字不完整",
        E::BareDecimalPointNumbersNotAllowed
        | E::UnaryPlusNumbersNotAllowed
        | E::HexadecimalNumbersNotAllowed => "数字格式无效",
        _ => "无效的符号",
    }
}

// The library's AST parser stops at the first error. Consume its tokens instead,
// recovering at the next member/value so missing commas can be fixed together.
// A stack of containers avoids recursive descent on deeply nested repository data.
pub(super) fn check(text: &str, jsonc: bool, issues: &mut Issues) {
    use Container::*;
    use Expect::*;
    let mut scanner = Scanner::new(
        text,
        &ScannerOptions {
            allow_single_quoted_strings: false,
            allow_hexadecimal_numbers: false,
            allow_unary_plus_numbers: false,
            allow_bare_decimal_point_numbers: false,
            allow_non_finite_numbers: false,
            allow_extended_string_escapes: false,
        },
    );
    let mut parents = Vec::new();
    let mut container = Root;
    let mut expect = Value;
    let mut comma = None;
    while !issues.full() {
        let prev = scanner.token_end();
        let token = match scanner.scan() {
            Err(error) => {
                let range = error.range();
                issues.push(range.start..range.end, lexical_error(error.kind()));
                return;
            }
            Ok(token) => token,
        };
        let start = scanner.token_start();
        if let Some(index) = text[prev..start].find(|c| !matches!(c, ' ' | '\t' | '\r' | '\n')) {
            issues.push(prev + index..prev + index + 1, "无效的空白字符");
        }
        let Some(token) = token else {
            if container != Root || expect != Separator {
                issues.push(start..start, container.missing_end());
            }
            return;
        };
        let span = start..scanner.token_end();
        match token {
            Token::CommentLine(_) | Token::CommentBlock(_) => {
                if !jsonc {
                    issues.push(span, "JSON 不允许注释");
                }
                continue;
            }
            Token::CloseBrace | Token::CloseBracket => {
                if container == Root {
                    issues.push(span, "多余的结束括号");
                    return;
                }
                if (container == Object) != matches!(token, Token::CloseBrace) {
                    issues.push(span, container.missing_end());
                } else if let Some(at) = comma {
                    if !jsonc {
                        issues.push(at..at + 1, "JSON 不允许尾逗号");
                    }
                } else if container == Object && matches!(expect, Value | Colon) {
                    issues.push(
                        span,
                        if expect == Value {
                            "缺少值"
                        } else {
                            "缺少冒号"
                        },
                    );
                }
                container = parents.pop().unwrap_or(Root);
                expect = Separator;
                comma = None;
                continue;
            }
            Token::Comma => {
                if container == Root || expect != Separator {
                    issues.push(
                        span,
                        if expect == Value {
                            "缺少值"
                        } else {
                            "多余的逗号"
                        },
                    );
                }
                expect = container.first();
                comma = Some(start);
                continue;
            }
            Token::Colon => {
                if expect != Colon {
                    issues.push(span, "多余的冒号");
                }
                expect = Value;
                comma = None;
                continue;
            }
            Token::String(_) => {
                if let Some(index) = text[span.clone()].find(|c: char| c.is_ascii_control()) {
                    issues.push(start + index..start + index + 1, "字符串包含无效字符");
                }
            }
            _ => {}
        }

        comma = None;
        match expect {
            Separator if container == Root => {
                issues.push(span, "根节点后存在多余内容");
                return;
            }
            Separator => {
                issues.push(span.clone(), "缺少逗号");
                expect = container.first();
            }
            Colon => {
                issues.push(span.clone(), "缺少冒号");
                expect = Value;
            }
            _ => {}
        }
        if expect == Key {
            if !matches!(token, Token::String(_)) {
                issues.push(span, "需要用双引号包围的属性名");
            }
            expect = Colon;
        } else if matches!(token, Token::OpenBracket | Token::OpenBrace) {
            parents.push(container);
            container = if matches!(token, Token::OpenBrace) {
                Object
            } else {
                Array
            };
            expect = container.first();
        } else {
            if matches!(token, Token::Word(_)) {
                issues.push(span, "无效的符号");
            }
            expect = Separator;
        }
    }
}
