//! Bounded by the entry's 256 characters. No shell, scripting runtime or I/O.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub text: String,
    pub css: bool,
}

pub fn evaluate(input: &str) -> Option<Result<Answer, &'static str>> {
    let explicit = input.starts_with('=');
    let s = input.strip_prefix('=').unwrap_or(input).trim();
    if s.len() > 512 || !s.starts_with(|c: char| c.is_ascii_digit() || ".(+-".contains(c)) {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if let Some((source, dest)) = lower.split_once(" to ") {
        return Some(convert(source, dest.trim()).ok_or("Check the value and units"));
    }
    if !explicit
        && (!s.contains(['+', '-', '*', '/', '^', '%', '×', '÷'])
            || s.contains(|c: char| c.is_alphabetic()))
    {
        return None;
    }
    let mut parser = Parser(s);
    Some(
        parser
            .expr(0)
            .filter(|_| parser.0.trim().is_empty())
            .map(|n| Answer {
                text: display(n),
                css: false,
            })
            .ok_or("Check the expression and any division by zero"),
    )
}

fn display(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    if !(1e-8..1e14).contains(&value.abs()) {
        return format!("{value:e}");
    }
    format!("{value:.10}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
}

struct Parser<'a>(&'a str);

impl Parser<'_> {
    fn take(&mut self, c: char) -> bool {
        self.0 = self.0.trim_start();
        if let Some(rest) = self.0.strip_prefix(c) {
            self.0 = rest;
            return true;
        }
        false
    }

    fn expr(&mut self, min: u8) -> Option<f64> {
        let mut n = if self.take('(') {
            let n = self.expr(0)?;
            self.take(')').then_some(n)?
        } else if self.take('-') {
            -self.expr(3)?
        } else if self.take('+') {
            self.expr(3)?
        } else {
            let end = self
                .0
                .find(|c: char| !c.is_ascii_digit() && c != '.')
                .unwrap_or(self.0.len());
            let (number, rest) = self.0.split_at(end);
            self.0 = rest;
            number.parse::<f64>().ok()?
        };
        loop {
            self.0 = self.0.trim_start();
            if self.take('%') {
                n /= 100.;
                continue;
            }
            let Some(op) = self.0.chars().next() else {
                break;
            };
            let precedence = match op {
                '+' | '-' => 1,
                '*' | '/' | '×' | '÷' => 2,
                '^' => 3,
                _ => break,
            };
            if precedence < min {
                break;
            }
            self.0 = &self.0[op.len_utf8()..];
            let rhs = self.expr(precedence + u8::from(op != '^'))?;
            n = match op {
                '+' => n + rhs,
                '-' => n - rhs,
                '*' | '×' => n * rhs,
                '/' | '÷' => n / rhs,
                _ => n.powf(rhs),
            };
            if !n.is_finite() {
                return None;
            }
        }
        n.is_finite().then_some(n)
    }
}

fn convert(source: &str, dest: &str) -> Option<Answer> {
    let split = source.find(|c: char| c.is_alphabetic() || c == '°')?;
    let n: f64 = source[..split].trim().parse().ok()?;
    let unit = source[split..].trim().trim_start_matches('°');
    let dest = dest.trim_start_matches('°');
    let groups: &[&[(&str, f64)]] = &[
        &[("px", 1.), ("rem", 16.)],
        &[
            ("mm", 0.001),
            ("cm", 0.01),
            ("m", 1.),
            ("km", 1000.),
            ("in", 0.0254),
            ("ft", 0.3048),
            ("yd", 0.9144),
            ("mi", 1609.344),
        ],
        &[
            ("mg", 0.001),
            ("g", 1.),
            ("kg", 1000.),
            ("lb", 453.59237),
            ("oz", 28.349523125),
        ],
        &[
            ("ms", 0.001),
            ("s", 1.),
            ("min", 60.),
            ("h", 3600.),
            ("d", 86400.),
        ],
        &[("ml", 0.001), ("l", 1.), ("gal", 3.785411784)],
        &[
            ("b", 1.),
            ("kb", 1e3),
            ("mb", 1e6),
            ("gb", 1e9),
            ("kib", 1024.),
            ("mib", 1048576.),
            ("gib", 1073741824.),
        ],
    ];
    let (value, label) = match (unit, dest) {
        ("c", "f") => (n * 1.8 + 32., "°F"),
        ("f", "c") => ((n - 32.) / 1.8, "°C"),
        _ => {
            let group = groups.iter().find(|g| g.iter().any(|(u, _)| *u == unit))?;
            let factor = |name| group.iter().find(|(u, _)| *u == name).map(|(_, f)| *f);
            (n * factor(unit)? / factor(dest)?, dest)
        }
    };
    value.is_finite().then(|| Answer {
        text: format!("{} {label}", display(value)),
        css: matches!(unit, "px" | "rem"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arithmetic() {
        for (s, result) in [
            ("42 * 19", "798"),
            ("2+3*4", "14"),
            ("-2^2", "-4"),
            ("(8 ÷ 4)^3", "8"),
            ("2^3^2", "512"),
            ("0.1+0.2", "0.3"),
            ("20% * 90", "18"),
            ("1920px to rem", "120 rem"),
            ("1.5 rem to px", "24 px"),
            ("32°F to C", "0 °C"),
            ("1 mi to km", "1.609344 km"),
            ("1 h to min", "60 min"),
        ] {
            assert_eq!(evaluate(s).unwrap().unwrap().text, result, "{s}");
        }
        for s in ["1/0", "1/0+2", "(3+1", "3**4", "1 kg to m", "10^900"] {
            assert!(evaluate(s).unwrap().is_err(), "{s}");
        }
        for s in ["@foo", "/invoice", ">docker ps", "3d printer", "42"] {
            assert!(evaluate(s).is_none());
        }
    }
}
