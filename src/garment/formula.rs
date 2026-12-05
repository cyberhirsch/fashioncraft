//! Arithmetic formulas over named values: the expressions a pattern-drafting file stores in
//! place of a number (`waist_circ/4 + #ease`). Evaluation is pure: the caller supplies every
//! name, and nothing is read from disk or the environment.
//!
//! Grammar, lowest precedence first: `a ? b : c`, `||`, `&&`, comparisons, `+ -`, `* /`,
//! unary `+ -`, `^` (right associative, binds tighter than a unary sign: `-2^2` is `-4`),
//! then numbers, names, calls and parentheses. Call arguments are separated by `;` or `,`.
//! Names start with a letter, `_`, `#` or `@` and continue with letters, digits and `_`.
//! A comparison is 1 when true and 0 when false. The result must be finite.

const MAX_LENGTH: usize = 4096;
const MAX_DEPTH: usize = 64;
const MAX_ARGUMENTS: usize = 64;

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Name(String),
    Symbol(&'static str),
}

fn tokens(source: &str) -> Result<Vec<Token>, String> {
    if source.len() > MAX_LENGTH {
        return Err("Formula exceeds 4096 bytes".into());
    }
    const SYMBOLS: [&str; 20] = [
        "<=", ">=", "==", "!=", "&&", "||", "+", "-", "*", "/", "^", "(", ")", ";", ",", "<", ">",
        "?", ":", "!",
    ];
    let chars: Vec<char> = source.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit()
            || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            // An exponent only when digits follow it, so `2e` stays a number and a name.
            if i < chars.len() && matches!(chars[i], 'e' | 'E') {
                let mut j = i + 1;
                if j < chars.len() && matches!(chars[j], '+' | '-') {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    while j < chars.len() && chars[j].is_ascii_digit() {
                        j += 1;
                    }
                    i = j;
                }
            }
            let text: String = chars[start..i].iter().collect();
            let value = text
                .parse::<f64>()
                .map_err(|_| format!("Invalid number in formula: {text}"))?;
            out.push(Token::Number(value));
        } else if c.is_alphabetic() || matches!(c, '_' | '#' | '@') {
            let start = i;
            i += 1;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push(Token::Name(chars[start..i].iter().collect()));
        } else {
            let rest: String = chars[i..chars.len().min(i + 2)].iter().collect();
            let symbol = SYMBOLS
                .iter()
                .find(|s| rest.starts_with(**s))
                .ok_or_else(|| format!("Unexpected character in formula: {c}"))?;
            if *symbol == "!" {
                return Err("Unexpected character in formula: !".into());
            }
            out.push(Token::Symbol(symbol));
            i += symbol.chars().count();
        }
    }
    Ok(out)
}

struct Parser<'a> {
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
    lookup: &'a mut dyn FnMut(&str) -> Result<f64, String>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }
    fn symbol(&mut self, symbol: &str) -> bool {
        if matches!(self.peek(), Some(Token::Symbol(s)) if *s == symbol) {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, symbol: &str) -> Result<(), String> {
        if self.symbol(symbol) {
            Ok(())
        } else {
            Err(format!("Formula expects `{symbol}`"))
        }
    }
    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("Formula is nested too deeply".into());
        }
        let value = f(self);
        self.depth -= 1;
        value
    }
    fn ternary(&mut self) -> Result<f64, String> {
        self.nested(|p| {
            let condition = p.or()?;
            if !p.symbol("?") {
                return Ok(condition);
            }
            let yes = p.ternary()?;
            p.expect(":")?;
            let no = p.ternary()?;
            Ok(if condition != 0. { yes } else { no })
        })
    }
    fn or(&mut self) -> Result<f64, String> {
        let mut value = self.and()?;
        while self.symbol("||") {
            let right = self.and()?;
            value = f64::from(value != 0. || right != 0.);
        }
        Ok(value)
    }
    fn and(&mut self) -> Result<f64, String> {
        let mut value = self.comparison()?;
        while self.symbol("&&") {
            let right = self.comparison()?;
            value = f64::from(value != 0. && right != 0.);
        }
        Ok(value)
    }
    fn comparison(&mut self) -> Result<f64, String> {
        let mut value = self.sum()?;
        loop {
            let test: fn(f64, f64) -> bool = if self.symbol("<=") {
                |a, b| a <= b
            } else if self.symbol(">=") {
                |a, b| a >= b
            } else if self.symbol("==") {
                |a, b| a == b
            } else if self.symbol("!=") {
                |a, b| a != b
            } else if self.symbol("<") {
                |a, b| a < b
            } else if self.symbol(">") {
                |a, b| a > b
            } else {
                return Ok(value);
            };
            let right = self.sum()?;
            value = f64::from(test(value, right));
        }
    }
    fn sum(&mut self) -> Result<f64, String> {
        let mut value = self.product()?;
        loop {
            if self.symbol("+") {
                value += self.product()?;
            } else if self.symbol("-") {
                value -= self.product()?;
            } else {
                return Ok(value);
            }
        }
    }
    fn product(&mut self) -> Result<f64, String> {
        let mut value = self.unary()?;
        loop {
            if self.symbol("*") {
                value *= self.unary()?;
            } else if self.symbol("/") {
                let divisor = self.unary()?;
                if divisor == 0. {
                    return Err("Formula divides by zero".into());
                }
                value /= divisor;
            } else {
                return Ok(value);
            }
        }
    }
    fn unary(&mut self) -> Result<f64, String> {
        self.nested(|p| {
            if p.symbol("-") {
                Ok(-p.unary()?)
            } else if p.symbol("+") {
                p.unary()
            } else {
                p.power()
            }
        })
    }
    fn power(&mut self) -> Result<f64, String> {
        let base = self.primary()?;
        if self.symbol("^") {
            // Right associative; the exponent may carry its own sign.
            let exponent = self.unary()?;
            Ok(base.powf(exponent))
        } else {
            Ok(base)
        }
    }
    fn primary(&mut self) -> Result<f64, String> {
        match self.peek().cloned() {
            Some(Token::Number(value)) => {
                self.at += 1;
                Ok(value)
            }
            Some(Token::Name(name)) => {
                self.at += 1;
                if self.symbol("(") {
                    let mut arguments = vec![];
                    if !self.symbol(")") {
                        loop {
                            if arguments.len() == MAX_ARGUMENTS {
                                return Err("Formula call has too many arguments".into());
                            }
                            arguments.push(self.ternary()?);
                            if self.symbol(")") {
                                break;
                            }
                            if !self.symbol(";") && !self.symbol(",") {
                                return Err("Formula expects `;` or `)` in a call".into());
                            }
                        }
                    }
                    call(&name, &arguments)
                } else if let Some(value) = constant(&name) {
                    Ok(value)
                } else {
                    (self.lookup)(&name)
                }
            }
            Some(Token::Symbol("(")) => {
                self.at += 1;
                let value = self.ternary()?;
                self.expect(")")?;
                Ok(value)
            }
            Some(Token::Symbol(s)) => Err(format!("Formula has an unexpected `{s}`")),
            None => Err("Formula ends early".into()),
        }
    }
}

fn constant(name: &str) -> Option<f64> {
    match name {
        "_pi" => Some(std::f64::consts::PI),
        "_e" => Some(std::f64::consts::E),
        _ => None,
    }
}

fn call(name: &str, a: &[f64]) -> Result<f64, String> {
    let one = |f: fn(f64) -> f64| match a {
        [x] => Ok(f(*x)),
        _ => Err(format!("{name}() takes one argument")),
    };
    let some = |f: fn(&[f64]) -> f64| {
        if a.is_empty() {
            Err(format!("{name}() needs at least one argument"))
        } else {
            Ok(f(a))
        }
    };
    match name {
        "sin" => one(f64::sin),
        "cos" => one(f64::cos),
        "tan" => one(f64::tan),
        "asin" => one(f64::asin),
        "acos" => one(f64::acos),
        "atan" => one(f64::atan),
        "sinD" => one(|x| x.to_radians().sin()),
        "cosD" => one(|x| x.to_radians().cos()),
        "tanD" => one(|x| x.to_radians().tan()),
        "asinD" => one(|x| x.asin().to_degrees()),
        "acosD" => one(|x| x.acos().to_degrees()),
        "atanD" => one(|x| x.atan().to_degrees()),
        "degTorad" => one(f64::to_radians),
        "radTodeg" => one(f64::to_degrees),
        "sqrt" => one(f64::sqrt),
        "abs" => one(f64::abs),
        "exp" => one(f64::exp),
        "ln" => one(f64::ln),
        "log" | "log10" => one(f64::log10),
        "log2" => one(f64::log2),
        "sign" => one(|x| {
            if x > 0. {
                1.
            } else if x < 0. {
                -1.
            } else {
                0.
            }
        }),
        "rint" | "round" => one(f64::round),
        "floor" => one(f64::floor),
        "ceil" => one(f64::ceil),
        "min" => some(|a| a.iter().copied().fold(f64::INFINITY, f64::min)),
        "max" => some(|a| a.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
        "sum" => some(|a| a.iter().sum()),
        "avg" => some(|a| a.iter().sum::<f64>() / a.len() as f64),
        "fmod" => match a {
            [x, y] if *y != 0. => Ok(x % y),
            [_, _] => Err("fmod() divides by zero".into()),
            _ => Err("fmod() takes two arguments".into()),
        },
        _ => Err(format!("Unknown formula function: {name}")),
    }
}

/// Evaluate `source`, asking `lookup` for every name that is not a constant or a function.
/// `lookup` returns the value or says why the name has none.
pub fn evaluate(
    source: &str,
    lookup: &mut dyn FnMut(&str) -> Result<f64, String>,
) -> Result<f64, String> {
    let tokens = tokens(source)?;
    if tokens.is_empty() {
        return Err("Formula is empty".into());
    }
    let mut parser = Parser {
        tokens,
        at: 0,
        depth: 0,
        lookup,
    };
    let value = parser.ternary()?;
    if parser.at != parser.tokens.len() {
        return Err("Formula has trailing text".into());
    }
    if !value.is_finite() {
        return Err("Formula result is not a finite number".into());
    }
    Ok(value)
}

/// The names a formula reads, in order of first use, without evaluating it. Function names
/// and constants are left out.
pub fn names(source: &str) -> Result<Vec<String>, String> {
    let tokens = tokens(source)?;
    let mut out: Vec<String> = vec![];
    for (i, token) in tokens.iter().enumerate() {
        if let Token::Name(name) = token
            && !matches!(tokens.get(i + 1), Some(Token::Symbol("(")))
            && constant(name).is_none()
            && !out.contains(name)
        {
            out.push(name.clone());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(source: &str) -> Result<f64, String> {
        evaluate(source, &mut |name| match name {
            "waist_circ" => Ok(70.),
            "#ease" => Ok(1.5),
            "@custom" => Ok(3.),
            "Line_A_B" => Ok(12.),
            _ => Err(format!("Unknown name: {name}")),
        })
    }

    #[test]
    fn precedence_associativity_and_signs() {
        assert_eq!(eval("1 + 2 * 3").unwrap(), 7.);
        assert_eq!(eval("(1 + 2) * 3").unwrap(), 9.);
        assert_eq!(eval("2 ^ 3 ^ 2").unwrap(), 512.);
        assert_eq!(eval("-2 ^ 2").unwrap(), -4.);
        assert_eq!(eval("2 ^ -1").unwrap(), 0.5);
        assert_eq!(eval("10 - 4 - 3").unwrap(), 3.);
        assert_eq!(eval("8 / 4 / 2").unwrap(), 1.);
        assert_eq!(eval("1.5e2 + .5").unwrap(), 150.5);
        assert_eq!(eval("- - 3").unwrap(), 3.);
    }

    #[test]
    fn names_calls_and_conditions() {
        assert_eq!(eval("waist_circ/4 + #ease").unwrap(), 19.);
        assert_eq!(eval("@custom * Line_A_B").unwrap(), 36.);
        assert_eq!(eval("max(1; 5; 3) + min(4, 2)").unwrap(), 7.);
        assert_eq!(eval("avg(2; 4) + sum(1; 2; 3)").unwrap(), 9.);
        assert!((eval("sinD(30)").unwrap() - 0.5).abs() < 1e-12);
        assert!((eval("sin(_pi / 2)").unwrap() - 1.).abs() < 1e-12);
        assert_eq!(eval("waist_circ > 60 ? 1 : 2").unwrap(), 1.);
        assert_eq!(
            eval("waist_circ < 60 || #ease >= 1.5 ? 10 : 20").unwrap(),
            10.
        );
        assert_eq!(eval("(1 < 2) && (2 != 2)").unwrap(), 0.);
        assert_eq!(
            names("waist_circ/4 + #ease + max(waist_circ; _pi)").unwrap(),
            ["waist_circ", "#ease"]
        );
    }

    #[test]
    fn failures_say_what_is_wrong() {
        assert!(eval("").unwrap_err().contains("empty"));
        assert!(eval("1 +").unwrap_err().contains("ends early"));
        assert!(eval("1 2").unwrap_err().contains("trailing"));
        assert!(eval("hip_circ").unwrap_err().contains("hip_circ"));
        assert!(eval("1 / 0").unwrap_err().contains("zero"));
        assert!(eval("sqrt(-1)").unwrap_err().contains("finite"));
        assert!(eval("nope(1)").unwrap_err().contains("nope"));
        assert!(eval("2 $ 3").unwrap_err().contains('$'));
        assert!(eval(&"(".repeat(200)).unwrap_err().contains("deeply"));
        assert!(eval(&"1+".repeat(3000)).unwrap_err().contains("4096"));
    }
}
