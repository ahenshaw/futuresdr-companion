//! The Python a GNU Radio Companion parameter is written in, worked out to a
//! number where that can be done without Python: literals, arithmetic, the
//! flowgraph's own variables and the usual `math` functions. Anything else
//! is an error that says what could not be read, for the import to report.

use std::collections::HashMap;

/// A Python number: `int` and `float` divide differently in Python 2.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    pub fn f64(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Float(f) => f,
        }
    }

    /// As Python would print it, near enough: `32000`, `0.5`, `1e-06`.
    pub fn show(self) -> String {
        match self {
            Num::Int(i) => i.to_string(),
            Num::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.0}"),
            Num::Float(f) => f.to_string(),
        }
    }
}

/// A worked-out expression, and the variables it read.
#[derive(Debug)]
pub struct Evaluated {
    pub value: Num,
    pub names: Vec<String>,
}

/// Work out `source` with `env` for the variables. GNU Radio 3.7 ran Python
/// 2, where `/` between two integers floors; `python2` says to do that too.
pub fn eval(source: &str, env: &HashMap<String, Num>, python2: bool) -> Result<Evaluated, String> {
    let tokens = tokenize(source)?;
    if tokens.is_empty() {
        return Err("it is empty".into());
    }
    let mut parser = Parser { tokens, at: 0, env, python2, names: Vec::new() };
    let value = parser.sum()?;
    if parser.at < parser.tokens.len() {
        return Err("it is more than one expression".into());
    }
    Ok(Evaluated { value, names: parser.names })
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(Num),
    Name(String),
    Op(&'static str),
    Open,
    Close,
    Comma,
}

fn tokenize(source: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && next.is_some_and(|n| n.is_ascii_digit())) {
            let start = i;
            let mut float = false;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_') {
                // An exponent's sign belongs to the number.
                if matches!(chars[i], 'e' | 'E') && matches!(chars.get(i + 1), Some('+' | '-')) {
                    i += 1;
                }
                float |= matches!(chars[i], '.' | 'e' | 'E');
                i += 1;
            }
            let text: String = chars[start..i].iter().filter(|c| **c != '_').collect();
            // Python 2's long suffix.
            let text = text.strip_suffix(['L', 'l']).unwrap_or(&text);
            if text.ends_with(['j', 'J']) {
                return Err(format!("{text} is a complex number"));
            }
            let num = if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
                i64::from_str_radix(hex, 16).map(Num::Int).ok()
            } else if float {
                text.parse().map(Num::Float).ok()
            } else {
                text.parse().map(Num::Int).ok().or_else(|| text.parse().map(Num::Float).ok())
            };
            out.push(Tok::Num(num.ok_or_else(|| format!("can't read the number {text}"))?));
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.') {
                i += 1;
            }
            out.push(Tok::Name(chars[start..i].iter().collect()));
        } else if c == '\'' || c == '"' {
            return Err("it is text, not a number".into());
        } else {
            let two: String = chars[i..chars.len().min(i + 2)].iter().collect();
            let (tok, len) = match (two.as_str(), c) {
                ("**", _) => (Tok::Op("**"), 2),
                ("//", _) => (Tok::Op("//"), 2),
                (_, '+') => (Tok::Op("+"), 1),
                (_, '-') => (Tok::Op("-"), 1),
                (_, '*') => (Tok::Op("*"), 1),
                (_, '/') => (Tok::Op("/"), 1),
                (_, '%') => (Tok::Op("%"), 1),
                (_, '(') => (Tok::Open, 1),
                (_, ')') => (Tok::Close, 1),
                (_, ',') => (Tok::Comma, 1),
                (_, '[') => return Err("it is a list".into()),
                _ => return Err(format!("it has `{c}` in it")),
            };
            out.push(tok);
            i += len;
        }
    }
    Ok(out)
}

struct Parser<'a> {
    tokens: Vec<Tok>,
    at: usize,
    env: &'a HashMap<String, Num>,
    python2: bool,
    names: Vec<String>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.at)
    }

    fn take_op(&mut self, ops: &[&'static str]) -> Option<&'static str> {
        match self.peek() {
            Some(Tok::Op(op)) if ops.contains(op) => {
                let op = *op;
                self.at += 1;
                Some(op)
            }
            _ => None,
        }
    }

    fn expect(&mut self, tok: Tok) -> Result<(), String> {
        if self.peek() == Some(&tok) {
            self.at += 1;
            Ok(())
        } else {
            Err("its brackets don't match".into())
        }
    }

    fn sum(&mut self) -> Result<Num, String> {
        let mut left = self.term()?;
        while let Some(op) = self.take_op(&["+", "-"]) {
            let right = self.term()?;
            left = self.binary(op, left, right)?;
        }
        Ok(left)
    }

    fn term(&mut self) -> Result<Num, String> {
        let mut left = self.unary()?;
        while let Some(op) = self.take_op(&["*", "/", "//", "%"]) {
            let right = self.unary()?;
            left = self.binary(op, left, right)?;
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Num, String> {
        match self.take_op(&["+", "-"]) {
            Some("-") => Ok(match self.unary()? {
                Num::Int(i) => Num::Int(-i),
                Num::Float(f) => Num::Float(-f),
            }),
            Some(_) => self.unary(),
            None => self.power(),
        }
    }

    fn power(&mut self) -> Result<Num, String> {
        let base = self.atom()?;
        if self.take_op(&["**"]).is_some() {
            // Right-associative, and binds tighter than a unary minus on
            // its left but not on its right: -2**-1 is -(2**(-1)).
            let exp = self.unary()?;
            return self.binary("**", base, exp);
        }
        Ok(base)
    }

    fn atom(&mut self) -> Result<Num, String> {
        let tok = self.peek().cloned().ok_or("it ends too soon")?;
        self.at += 1;
        match tok {
            Tok::Num(n) => Ok(n),
            Tok::Open => {
                let inner = self.sum()?;
                self.expect(Tok::Close)?;
                Ok(inner)
            }
            Tok::Name(name) if self.peek() == Some(&Tok::Open) => {
                self.at += 1;
                let mut args = Vec::new();
                if self.peek() != Some(&Tok::Close) {
                    loop {
                        args.push(self.sum()?);
                        if self.peek() == Some(&Tok::Comma) {
                            self.at += 1;
                        } else {
                            break;
                        }
                    }
                }
                self.expect(Tok::Close)?;
                call(&name, &args)
            }
            Tok::Name(name) => self.name(&name),
            _ => Err("it is not an expression this can read".into()),
        }
    }

    fn name(&mut self, name: &str) -> Result<Num, String> {
        if let Some(value) = self.env.get(name) {
            if !self.names.iter().any(|n| n == name) {
                self.names.push(name.to_owned());
            }
            return Ok(*value);
        }
        match library_name(name) {
            "pi" => Ok(Num::Float(std::f64::consts::PI)),
            "e" if name != "e" => Ok(Num::Float(std::f64::consts::E)),
            "True" => Ok(Num::Int(1)),
            "False" => Ok(Num::Int(0)),
            _ => Err(format!("`{name}` is not a number this knows")),
        }
    }

    fn binary(&self, op: &str, a: Num, b: Num) -> Result<Num, String> {
        use Num::{Float, Int};
        let zero = || Err::<Num, String>("it divides by zero".into());
        Ok(match (op, a, b) {
            ("+", Int(x), Int(y)) => x.checked_add(y).map_or(Float(x as f64 + y as f64), Int),
            ("-", Int(x), Int(y)) => x.checked_sub(y).map_or(Float(x as f64 - y as f64), Int),
            ("*", Int(x), Int(y)) => x.checked_mul(y).map_or(Float(x as f64 * y as f64), Int),
            ("+", ..) => Float(a.f64() + b.f64()),
            ("-", ..) => Float(a.f64() - b.f64()),
            ("*", ..) => Float(a.f64() * b.f64()),
            ("/" | "//" | "%", _, _) if b.f64() == 0.0 => return zero(),
            ("/", Int(x), Int(y)) if self.python2 => Int(x.div_euclid(y) - i64::from(y < 0 && x.rem_euclid(y) != 0)),
            ("/", ..) => Float(a.f64() / b.f64()),
            ("//", Int(x), Int(y)) => Int((x as f64 / y as f64).floor() as i64),
            ("//", ..) => Float((a.f64() / b.f64()).floor()),
            ("%", Int(x), Int(y)) => Int(((x % y) + y) % y),
            ("%", ..) => Float(a.f64() - b.f64() * (a.f64() / b.f64()).floor()),
            ("**", Int(x), Int(y)) if (0..64).contains(&y) => {
                x.checked_pow(y as u32).map_or(Float((x as f64).powi(y as i32)), Int)
            }
            ("**", ..) => Float(a.f64().powf(b.f64())),
            _ => unreachable!("only these operators are parsed"),
        })
    }
}

/// `math.sqrt`, `numpy.sqrt` and `sqrt` are one function here.
fn library_name(name: &str) -> &str {
    ["math.", "numpy.", "np.", "cmath.", "scipy."]
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(name)
}

fn call(name: &str, args: &[Num]) -> Result<Num, String> {
    let one = || match args {
        [x] => Ok(x.f64()),
        _ => Err(format!("{name}() takes one number here")),
    };
    let float = |f: f64| Ok(Num::Float(f));
    match library_name(name) {
        "int" => Ok(Num::Int(one()?.trunc() as i64)),
        "float" => float(one()?),
        "abs" => match args {
            [Num::Int(i)] => Ok(Num::Int(i.abs())),
            _ => float(one()?.abs()),
        },
        "round" => match args {
            [x] => Ok(Num::Int(x.f64().round() as i64)),
            [x, digits] => {
                let scale = 10f64.powi(digits.f64() as i32);
                float((x.f64() * scale).round() / scale)
            }
            _ => Err("round() takes one or two numbers".into()),
        },
        "ceil" => Ok(Num::Int(one()?.ceil() as i64)),
        "floor" => Ok(Num::Int(one()?.floor() as i64)),
        "sqrt" => float(one()?.sqrt()),
        "exp" => float(one()?.exp()),
        "log10" => float(one()?.log10()),
        "log" => match args {
            [x] => float(x.f64().ln()),
            [x, base] => float(x.f64().log(base.f64())),
            _ => Err("log() takes one or two numbers".into()),
        },
        "sin" => float(one()?.sin()),
        "cos" => float(one()?.cos()),
        "tan" => float(one()?.tan()),
        "atan" => float(one()?.atan()),
        "pow" => match args {
            [x, y] => float(x.f64().powf(y.f64())),
            _ => Err("pow() takes two numbers".into()),
        },
        "min" | "max" if !args.is_empty() => {
            let pick = if library_name(name) == "min" { f64::lt } else { f64::gt };
            let mut best = args[0];
            for &arg in &args[1..] {
                if pick(&arg.f64(), &best.f64()) {
                    best = arg;
                }
            }
            Ok(best)
        }
        _ => Err(format!("{name}() is not a function this knows")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval3(source: &str) -> Num {
        let env = HashMap::from([("samp_rate".to_owned(), Num::Int(32000)), ("decim".to_owned(), Num::Int(3))]);
        eval(source, &env, false).unwrap_or_else(|e| panic!("{source}: {e}")).value
    }

    #[test]
    fn reads_python_arithmetic() {
        assert_eq!(eval3("32000"), Num::Int(32000));
        assert_eq!(eval3("96e3"), Num::Float(96000.0));
        assert_eq!(eval3(".005"), Num::Float(0.005));
        assert_eq!(eval3("samp_rate / 2"), Num::Float(16000.0));
        assert_eq!(eval3("samp_rate // decim"), Num::Int(10666));
        assert_eq!(eval3("-2**2"), Num::Int(-4));
        assert_eq!(eval3("2**-1"), Num::Float(0.5));
        assert_eq!(eval3("int(samp_rate / 1000)"), Num::Int(32));
        assert_eq!(eval3("max(1, 2.5, 2)"), Num::Float(2.5));
        assert_eq!(eval3("-7 % 3"), Num::Int(2));
        assert!((eval3("2*math.pi").f64() - std::f64::consts::TAU).abs() < 1e-12);
    }

    #[test]
    fn python2_floors_integer_division() {
        let env = HashMap::new();
        assert_eq!(eval("7/2", &env, true).unwrap().value, Num::Int(3));
        assert_eq!(eval("-7/2", &env, true).unwrap().value, Num::Int(-4));
        assert_eq!(eval("7/2.0", &env, true).unwrap().value, Num::Float(3.5));
        assert_eq!(eval("7/2", &env, false).unwrap().value, Num::Float(3.5));
    }

    #[test]
    fn says_what_it_read_and_what_it_could_not() {
        let env = HashMap::from([("samp_rate".to_owned(), Num::Int(32000))]);
        assert_eq!(eval("samp_rate/samp_rate", &env, false).unwrap().names, ["samp_rate"]);
        assert!(eval("firdes.low_pass(1, samp_rate, 1e3, 1e2)", &env, false).unwrap_err().contains("firdes.low_pass"));
        assert!(eval("'title'", &env, false).unwrap_err().contains("text"));
        assert!(eval("1j", &env, false).unwrap_err().contains("complex"));
        assert!(eval("[1, 2]", &env, false).unwrap_err().contains("list"));
        assert!(eval("(1", &env, false).is_err());
    }
}
