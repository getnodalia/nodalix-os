//! Tokens to a number: a recursive descent parser that evaluates as it goes.

use std::fmt;

use crate::lexer::{tokenize, Token};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The text is not an expression.
    Syntax,
    DivisionByZero,
    /// A value the operation has no answer for (the root of a negative number…).
    Domain,
    /// The result is too large or not a number.
    Overflow,
    TooLong,
    /// Nested so deeply that evaluating it would exhaust the stack.
    TooDeep,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Syntax => "syntax",
            Self::DivisionByZero => "division by zero",
            Self::Domain => "domain",
            Self::Overflow => "overflow",
            Self::TooLong => "too long",
            Self::TooDeep => "too deep",
        })
    }
}

impl std::error::Error for Error {}

/// What sine, cosine and tangent take and what the inverse functions give.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Angle {
    #[default]
    Degrees,
    Radians,
}

const MAX_DEPTH: usize = 64;

/// The value of `text`. `ans` is what the name `ans` stands for.
pub fn evaluate(text: &str, angle: Angle, ans: f64) -> Result<f64, Error> {
    let tokens = tokenize(text)?;
    if tokens.is_empty() {
        return Err(Error::Syntax);
    }
    let mut parser = Parser {
        tokens,
        at: 0,
        angle,
        ans,
        depth: 0,
    };
    let value = parser.sum()?;
    if parser.at != parser.tokens.len() {
        return Err(Error::Syntax);
    }
    finite(value)
}

fn finite(value: f64) -> Result<f64, Error> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(Error::Overflow)
    }
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    angle: Angle,
    ans: f64,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn eat(&mut self, token: &Token) -> bool {
        if self.peek() == Some(token) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    /// `a + b`, `a − b`. A percentage on the right is a share of the left: `200 + 10%` is 220.
    fn sum(&mut self) -> Result<f64, Error> {
        let mut left = self.product()?;
        loop {
            let plus = if self.eat(&Token::Plus) {
                true
            } else if self.eat(&Token::Minus) {
                false
            } else {
                return Ok(left);
            };
            let start = self.at;
            let right = self.product()?;
            let right = if self.tokens[start..self.at].last() == Some(&Token::Percent)
                && self.is_plain_percent(start)
            {
                left * right
            } else {
                right
            };
            left = finite(if plus { left + right } else { left - right })?;
        }
    }

    /// Whether the tokens from `start` are a single number followed by `%`.
    fn is_plain_percent(&self, start: usize) -> bool {
        matches!(
            self.tokens[start..self.at],
            [Token::Number(_), Token::Percent]
        )
    }

    fn product(&mut self) -> Result<f64, Error> {
        let mut left = self.unary()?;
        loop {
            if self.eat(&Token::Star) {
                left = finite(left * self.unary()?)?;
            } else if self.eat(&Token::Slash) {
                let right = self.unary()?;
                if right == 0.0 {
                    return Err(Error::DivisionByZero);
                }
                left = finite(left / right)?;
            } else if self.starts_value() {
                // `2(3+4)`, `2pi`: a value next to a value multiplies.
                left = finite(left * self.unary()?)?;
            } else {
                return Ok(left);
            }
        }
    }

    fn starts_value(&self) -> bool {
        matches!(
            self.peek(),
            Some(Token::Number(_) | Token::Name(_) | Token::Open)
        )
    }

    fn unary(&mut self) -> Result<f64, Error> {
        if self.eat(&Token::Minus) {
            return Ok(-self.unary()?);
        }
        if self.eat(&Token::Plus) {
            return self.unary();
        }
        self.power()
    }

    /// `a ^ b` is right associative, and binds tighter than a minus in front: `-2^2` is −4.
    fn power(&mut self) -> Result<f64, Error> {
        let base = self.postfix()?;
        if self.eat(&Token::Caret) {
            let exponent = self.unary()?;
            let value = base.powf(exponent);
            if value.is_nan() {
                return Err(Error::Domain);
            }
            return finite(value);
        }
        Ok(base)
    }

    fn postfix(&mut self) -> Result<f64, Error> {
        let mut value = self.atom()?;
        loop {
            if self.eat(&Token::Percent) {
                value /= 100.0;
            } else if self.eat(&Token::Bang) {
                value = factorial(value)?;
            } else {
                return Ok(value);
            }
        }
    }

    fn atom(&mut self) -> Result<f64, Error> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Error::TooDeep);
        }
        let result = self.atom_inner();
        self.depth -= 1;
        result
    }

    fn atom_inner(&mut self) -> Result<f64, Error> {
        match self.tokens.get(self.at).cloned() {
            Some(Token::Number(n)) => {
                self.at += 1;
                Ok(n)
            }
            Some(Token::Open) => {
                self.at += 1;
                let value = self.sum()?;
                // A missing closing parenthesis at the end is forgiven: `(2+3` is 5.
                if self.at < self.tokens.len() && !self.eat(&Token::Close) {
                    return Err(Error::Syntax);
                }
                Ok(value)
            }
            Some(Token::Name(name)) => {
                self.at += 1;
                self.name(&name)
            }
            _ => Err(Error::Syntax),
        }
    }

    fn name(&mut self, name: &str) -> Result<f64, Error> {
        match name {
            "pi" => return Ok(std::f64::consts::PI),
            "e" => return Ok(std::f64::consts::E),
            "ans" => return Ok(self.ans),
            "tau" => return Ok(std::f64::consts::TAU),
            _ => {}
        }
        // A function: with parentheses, or a bare argument (`sqrt 9`).
        let argument = if self.peek() == Some(&Token::Open) {
            self.at += 1;
            let first = self.sum()?;
            let mut args = vec![first];
            while self.eat(&Token::Comma) {
                args.push(self.sum()?);
            }
            if self.at < self.tokens.len() && !self.eat(&Token::Close) {
                return Err(Error::Syntax);
            }
            args
        } else {
            vec![self.unary()?]
        };
        self.call(name, &argument)
    }

    fn angle_in(&self, x: f64) -> f64 {
        match self.angle {
            Angle::Degrees => x.to_radians(),
            Angle::Radians => x,
        }
    }

    fn angle_out(&self, x: f64) -> f64 {
        match self.angle {
            Angle::Degrees => x.to_degrees(),
            Angle::Radians => x,
        }
    }

    fn call(&self, name: &str, args: &[f64]) -> Result<f64, Error> {
        let one = |f: fn(f64) -> f64| match args {
            [x] => Ok(f(*x)),
            _ => Err(Error::Syntax),
        };
        let value = match name {
            "sqrt" | "raiz" => match args {
                [x] if *x < 0.0 => return Err(Error::Domain),
                _ => one(f64::sqrt)?,
            },
            "cbrt" => one(f64::cbrt)?,
            "abs" => one(f64::abs)?,
            "floor" => one(f64::floor)?,
            "ceil" => one(f64::ceil)?,
            "round" => match args {
                [x] => x.round(),
                [x, digits] if digits.abs() <= 15.0 => {
                    let k = 10f64.powi(digits.round() as i32);
                    (x * k).round() / k
                }
                _ => return Err(Error::Syntax),
            },
            "exp" => one(f64::exp)?,
            "ln" => match args {
                [x] if *x <= 0.0 => return Err(Error::Domain),
                _ => one(f64::ln)?,
            },
            "log" | "log10" => match args {
                [x] if *x <= 0.0 => return Err(Error::Domain),
                _ => one(f64::log10)?,
            },
            "log2" => match args {
                [x] if *x <= 0.0 => return Err(Error::Domain),
                _ => one(f64::log2)?,
            },
            "sin" | "sen" => self.angle_in(one(|x| x)?).sin(),
            "cos" => self.angle_in(one(|x| x)?).cos(),
            "tan" => {
                let x = self.angle_in(one(|x| x)?);
                if x.cos().abs() < 1e-12 {
                    return Err(Error::Domain);
                }
                x.tan()
            }
            "asin" | "arcsin" => match args {
                [x] if x.abs() > 1.0 => return Err(Error::Domain),
                _ => self.angle_out(one(f64::asin)?),
            },
            "acos" | "arccos" => match args {
                [x] if x.abs() > 1.0 => return Err(Error::Domain),
                _ => self.angle_out(one(f64::acos)?),
            },
            "atan" | "arctan" => self.angle_out(one(f64::atan)?),
            "min" if !args.is_empty() => args.iter().copied().fold(f64::INFINITY, f64::min),
            "max" if !args.is_empty() => args.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            "pow" => match args {
                [a, b] => a.powf(*b),
                _ => return Err(Error::Syntax),
            },
            _ => return Err(Error::Syntax),
        };
        if value.is_nan() {
            return Err(Error::Domain);
        }
        // sin(180°) is 1.2e-16, not 0: results that are only rounding noise are zero.
        let value = if value.abs() < 1e-14 && matches!(name, "sin" | "sen" | "cos" | "tan") {
            0.0
        } else {
            value
        };
        finite(value)
    }
}

/// `n!` for whole numbers up to 170, the largest that fits a double.
fn factorial(n: f64) -> Result<f64, Error> {
    if n < 0.0 || n.fract() != 0.0 {
        return Err(Error::Domain);
    }
    if n > 170.0 {
        return Err(Error::Overflow);
    }
    Ok((2..=n as u32).fold(1.0, |acc, k| acc * f64::from(k)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(text: &str) -> Result<f64, Error> {
        evaluate(text, Angle::Degrees, 0.0)
    }

    fn close(text: &str, want: f64) {
        let got = eval(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert!((got - want).abs() < 1e-9, "{text} = {got}, want {want}");
    }

    #[test]
    fn arithmetic_and_precedence() {
        close("1+2*3", 7.0);
        close("(1+2)*3", 9.0);
        close("10-4-3", 3.0);
        close("100/5/2", 10.0);
        close("2^3^2", 512.0);
        close("-2^2", -4.0);
        close("2*-3", -6.0);
        close("--4", 4.0);
        close("7 × 6", 42.0);
        close("9 ÷ 3", 3.0);
        close("3x4", 12.0);
    }

    #[test]
    fn implicit_multiplication() {
        close("2(3+4)", 14.0);
        close("2pi", 2.0 * std::f64::consts::PI);
        close("(1+1)(2+2)", 8.0);
    }

    #[test]
    fn percentages() {
        close("50%", 0.5);
        close("200+10%", 220.0);
        close("200-10%", 180.0);
        close("200*10%", 20.0);
        close("(200)+(10%)", 200.1);
    }

    #[test]
    fn functions_and_constants() {
        close("sqrt(16)", 4.0);
        close("sqrt 9", 3.0);
        close("√16", 4.0);
        close("abs(-3)", 3.0);
        close("ln(e)", 1.0);
        close("log(1000)", 3.0);
        close("exp(0)", 1.0);
        close("max(1;5;3)", 5.0);
        close("min(4;2)", 2.0);
        close("round(2.567; 2)", 2.57);
        close("5!", 120.0);
        close("ans*2", 0.0);
    }

    #[test]
    fn angles() {
        close("sin(30)", 0.5);
        close("cos(60)", 0.5);
        close("sin(180)", 0.0);
        assert_eq!(eval("sin(180)").unwrap(), 0.0);
        close("atan(1)", 45.0);
        let r = evaluate("sin(pi/2)", Angle::Radians, 0.0).unwrap();
        assert!((r - 1.0).abs() < 1e-12);
        assert_eq!(eval("tan(90)"), Err(Error::Domain));
    }

    #[test]
    fn answers_are_remembered() {
        assert_eq!(evaluate("ans+1", Angle::Degrees, 41.0), Ok(42.0));
    }

    #[test]
    fn errors_are_values_not_panics() {
        assert_eq!(eval("1/0"), Err(Error::DivisionByZero));
        assert_eq!(eval("sqrt(-1)"), Err(Error::Domain));
        assert_eq!(eval("ln(0)"), Err(Error::Domain));
        assert_eq!(eval("(-8)^0.5"), Err(Error::Domain));
        assert_eq!(eval("10^400"), Err(Error::Overflow));
        assert_eq!(eval("171!"), Err(Error::Overflow));
        assert_eq!(eval("2.5!"), Err(Error::Domain));
        assert_eq!(eval(""), Err(Error::Syntax));
        assert_eq!(eval("2+"), Err(Error::Syntax));
        assert_eq!(eval("*2"), Err(Error::Syntax));
        assert_eq!(eval("2 3 ) 4"), Err(Error::Syntax));
        assert_eq!(eval("foo(2)"), Err(Error::Syntax));
        assert_eq!(eval("sqrt(1;2)"), Err(Error::Syntax));
        // A comma is a decimal mark, never a separator.
        close("sqrt(2,25)", 1.5);
    }

    #[test]
    fn a_missing_close_is_forgiven() {
        close("(2+3", 5.0);
        close("sqrt(16", 4.0);
    }

    #[test]
    fn deep_nesting_does_not_overflow_the_stack() {
        let text = format!("{}1{}", "(".repeat(5000 / 2), ")".repeat(5000 / 2));
        assert!(eval(&text).is_err());
        let deep = format!("{}1", "-".repeat(1000));
        // A run of minus signs is iterative enough to be refused or evaluated, never a crash.
        let _ = eval(&deep);
    }
}
