//! A small calculator for the launcher: numbers, the usual operators, brackets, percent, a few
//! functions, and conversions between everyday units.

struct Parser<'a> {
    rest: &'a str,
    /// Something was calculated. A bare number needs no answer.
    worked: bool,
}

/// Result of an expression, or `None` when the text is not one.
pub fn evaluate(text: &str) -> Option<f64> {
    let clean = text
        .trim()
        .trim_end_matches('=')
        .to_lowercase()
        .replace(['×', '·'], "*")
        .replace(['÷', ':'], "/")
        .replace('−', "-")
        .replace('π', "pi");
    let mut p = Parser { rest: &clean, worked: false };
    let v = p.sum()?;
    p.space();
    (p.rest.is_empty() && p.worked && v.is_finite()).then_some(v)
}

impl Parser<'_> {
    fn space(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn eat(&mut self, token: &str) -> bool {
        self.space();
        match self.rest.strip_prefix(token) {
            Some(r) => {
                self.rest = r;
                true
            }
            None => false,
        }
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product(false)?;
        loop {
            let sign = if self.eat("+") {
                1.0
            } else if self.eat("-") {
                -1.0
            } else {
                return Some(v);
            };
            self.worked = true;
            let mut w = self.product(true)?;
            // "80 + 15 %" adds fifteen percent of eighty, as pocket calculators do.
            if self.eat("%") {
                w = v * w / 100.0;
            }
            v += sign * w;
        }
    }

    /// `added` leaves a percent sign after a single number to the sum it belongs to.
    fn product(&mut self, added: bool) -> Option<f64> {
        let mut v = self.power()?;
        let mut single = true;
        loop {
            if self.eat("*") {
                v *= self.power()?;
            } else if self.eat("/") {
                v /= self.power()?;
            } else if self.eat("mod ") {
                v %= self.power()?;
            } else {
                let here = self.rest;
                if self.eat("%") {
                    self.space();
                    if self.eat("of ") {
                        v = v / 100.0 * self.power()?;
                        self.worked = true;
                        continue;
                    }
                    if added && single && (self.rest.is_empty() || self.rest.starts_with(['+', '-', ')'])) {
                        self.rest = here;
                        return Some(v);
                    }
                    v /= 100.0;
                    self.worked = true;
                    single = false;
                    continue;
                }
                return Some(v);
            }
            self.worked = true;
            single = false;
        }
    }

    fn power(&mut self) -> Option<f64> {
        if self.eat("-") {
            return Some(-self.power()?);
        }
        let base = self.atom()?;
        if self.eat("^") || self.eat("**") {
            self.worked = true;
            return Some(base.powf(self.power()?));
        }
        Some(base)
    }

    fn atom(&mut self) -> Option<f64> {
        self.space();
        if self.eat("(") {
            let v = self.sum()?;
            return self.eat(")").then_some(v);
        }
        type F = fn(f64) -> f64;
        const CALLS: [(&str, F); 12] = [
            ("sqrt", f64::sqrt),
            ("√", f64::sqrt),
            ("abs", f64::abs),
            ("sin", |x| x.to_radians().sin()),
            ("cos", |x| x.to_radians().cos()),
            ("tan", |x| x.to_radians().tan()),
            ("log", f64::log10),
            ("ln", f64::ln),
            ("exp", f64::exp),
            ("round", f64::round),
            ("floor", f64::floor),
            ("ceil", f64::ceil),
        ];
        for (name, f) in CALLS {
            if self.eat(name) {
                let v = self.atom()?;
                self.worked = true;
                return Some(f(v));
            }
        }
        if self.eat("pi") {
            return Some(std::f64::consts::PI);
        }
        let n = self.rest.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',').unwrap_or(self.rest.len());
        let (digits, rest) = self.rest.split_at(n);
        let v = number(digits)?;
        self.rest = rest;
        Some(v)
    }
}

/// "1,250.5" and "1250,5": the last separator is the decimal one unless it groups thousands.
fn number(s: &str) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    let commas = s.matches(',').count();
    let plain = if commas == 0 {
        s.to_owned()
    } else if s.contains('.') || commas > 1 || s.split(',').next_back().is_some_and(|t| t.len() == 3 && s.len() > 4) {
        s.replace(',', "")
    } else {
        s.replace(',', ".")
    };
    plain.parse().ok()
}

/// Names of a unit, what it measures, its size, and where its zero lies.
const UNITS: &[(&[&str], u8, f64, f64)] = &[
    (&["mm", "millimetres", "millimeters"], 0, 0.001, 0.0),
    (&["cm", "centimetres", "centimeters"], 0, 0.01, 0.0),
    (&["m", "metres", "meters", "metre", "meter"], 0, 1.0, 0.0),
    (&["km", "kilometres", "kilometers"], 0, 1000.0, 0.0),
    (&["in", "inch", "inches"], 0, 0.0254, 0.0),
    (&["ft", "feet", "foot"], 0, 0.3048, 0.0),
    (&["yd", "yard", "yards"], 0, 0.9144, 0.0),
    (&["mi", "mile", "miles"], 0, 1609.344, 0.0),
    (&["g", "gram", "grams"], 1, 0.001, 0.0),
    (&["kg", "kilo", "kilos", "kilograms"], 1, 1.0, 0.0),
    (&["t", "tonne", "tonnes"], 1, 1000.0, 0.0),
    (&["oz", "ounce", "ounces"], 1, 0.028_349_523_125, 0.0),
    (&["lb", "lbs", "pound", "pounds"], 1, 0.453_592_37, 0.0),
    (&["st", "stone"], 1, 6.350_293_18, 0.0),
    (&["ml", "millilitres", "milliliters"], 2, 0.001, 0.0),
    (&["l", "litre", "litres", "liter", "liters"], 2, 1.0, 0.0),
    (&["pt", "pint", "pints"], 2, 0.568_261_25, 0.0),
    (&["gal", "gallon", "gallons"], 2, 4.546_09, 0.0),
    (&["s", "sec", "seconds"], 3, 1.0, 0.0),
    (&["min", "minute", "minutes"], 3, 60.0, 0.0),
    (&["h", "hour", "hours"], 3, 3600.0, 0.0),
    (&["d", "day", "days"], 3, 86_400.0, 0.0),
    (&["week", "weeks"], 3, 604_800.0, 0.0),
    (&["kb"], 4, 1.0e3, 0.0),
    (&["mb"], 4, 1.0e6, 0.0),
    (&["gb"], 4, 1.0e9, 0.0),
    (&["tb"], 4, 1.0e12, 0.0),
    (&["gib"], 4, 1_073_741_824.0, 0.0),
    (&["km/h", "kmh", "kph"], 5, 1.0 / 3.6, 0.0),
    (&["mph"], 5, 0.447_04, 0.0),
    (&["m/s"], 5, 1.0, 0.0),
    (&["c", "°c", "celsius"], 6, 1.0, 273.15),
    (&["f", "°f", "fahrenheit"], 6, 5.0 / 9.0, 459.67 * 5.0 / 9.0),
    (&["k", "kelvin"], 6, 1.0, 0.0),
];

/// "12 km in miles" gives the number and the name of the unit.
pub fn convert(text: &str) -> Option<(f64, String)> {
    let t = text.trim().to_lowercase();
    let (from, to) = t.rsplit_once(" in ").or_else(|| t.rsplit_once(" to ")).or_else(|| t.rsplit_once(" as "))?;
    let from = from.trim();
    let n = from.find(|c: char| !c.is_ascii_digit() && !"., -+*/()".contains(c))?;
    let (amount, unit) = from.split_at(n);
    let amount = number(amount.trim()).or_else(|| amount.trim().parse().ok()).or_else(|| evaluate(amount))?;
    let find = |n: &str| UNITS.iter().find(|u| u.0.contains(&n));
    let (a, b) = (find(unit.trim())?, find(to.trim())?);
    if a.1 != b.1 || std::ptr::eq(a, b) {
        return None;
    }
    let v = (amount * a.2 + a.3 - b.3) / b.2;
    // Four decimals are plenty, small results keep six digits.
    let grain = if v.abs() >= 1.0 { 1.0e4 } else { 1.0e6 / 10f64.powf(v.abs().max(1.0e-12).log10().ceil()) };
    let name = match b.0[0] {
        "c" => "°C",
        "f" => "°F",
        "k" => "K",
        _ => to.trim(),
    };
    Some(((v * grain).round() / grain, name.to_owned()))
}

/// Up to ten digits, without trailing zeros, with spaces between thousands.
pub fn show(v: f64) -> String {
    if v != 0.0 && (v.abs() >= 1.0e15 || v.abs() < 1.0e-6) {
        return format!("{v:.6e}");
    }
    let whole = v.abs().trunc();
    let digits = if whole < 1.0 { 1 } else { whole.log10() as usize + 1 };
    let s = format!("{:.*}", 10usize.saturating_sub(digits).min(8), v.abs());
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let frac = frac.trim_end_matches('0');
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) && int.len() > 4 {
            out.push('\u{202F}');
        }
        out.push(c);
    }
    if !frac.is_empty() {
        out.push('.');
        out.push_str(frac);
    }
    if v < 0.0 && out != "0" { format!("-{out}") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is(text: &str, v: f64) {
        let got = evaluate(text).unwrap_or_else(|| panic!("{text} gives nothing"));
        assert!((got - v).abs() < 1.0e-9 * v.abs().max(1.0), "{text} = {got}, not {v}");
    }

    #[test]
    fn arithmetic() {
        is("2+3*4", 14.0);
        is("(2+3)*4", 20.0);
        is("2^3^2", 512.0);
        is("-3 + 5", 2.0);
        is("10/4", 2.5);
        is("sqrt(16) + 1", 5.0);
        is("sin 90", 1.0);
        is("2*pi", std::f64::consts::TAU);
        is("1,250.5 * 2", 2501.0);
        is("2,5 * 2", 5.0);
        is("12 × 3 =", 36.0);
    }

    #[test]
    fn percent() {
        is("15% of 80", 12.0);
        is("80 + 15%", 92.0);
        is("200 - 10 %", 180.0);
        is("50 * 10%", 5.0);
    }

    #[test]
    fn words_and_plain_numbers_are_not_sums() {
        for t in ["", "42", "notepad", "2 +", "3 apples", "1/0", "c++", "7-zip", "(1+2"] {
            assert_eq!(evaluate(t), None, "{t}");
        }
    }

    #[test]
    fn units() {
        let near = |t: &str, v: f64, u: &str| {
            let (n, name) = convert(t).unwrap_or_else(|| panic!("{t}"));
            assert!((n - v).abs() < 0.001 && name == u, "{t}: {n} {name}");
        };
        near("10 km in miles", 6.2137, "miles");
        near("100 f to c", 37.7778, "°C");
        near("5ft in cm", 152.4, "cm");
        near("1,5 l in ml", 1500.0, "ml");
        assert!(convert("10 km in kg").is_none());
        assert!(convert("files in use").is_none());
    }

    #[test]
    fn results_read_well() {
        assert_eq!(show(0.1 + 0.2), "0.3");
        assert_eq!(show(-1234567.5), "-1\u{202F}234\u{202F}567.5");
        assert_eq!(show(1024.0), "1024");
        assert_eq!(show(0.0), "0");
    }
}
