//! `DateCheckFilter` (`AbstractDateCheckWithSuggestionsFilter`) and `NewYearDateFilter` (`AbstractNewYearDateFilter`)
//! of LanguageTool 6.8 for Spanish (`DateFilterHelper`), line by line, with a proleptic Gregorian calendar.

use super::{FilterChanges, FilterInput};
use crate::rule::engine::composition::GraphId;
use crate::types::*;
use serde::{Deserialize, Serialize};

/// Days since 1970-01-01 of a valid date (`month` 1-12), as Java's strict `GregorianCalendar` (`setLenient(false)`);
/// `None` if the date does not exist.
// TODO: Java uses the Julian calendar before 1582-10-15
fn days_from_civil(year: i64, month: i64, day: i64) -> Option<i64> {
    if year < 1 || !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146097 + doe - 719468)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        _ => 28,
    }
}

/// `Calendar.DAY_OF_WEEK` (1 Sunday ... 7 Saturday) of a valid date.
fn day_of_week(year: i64, month: i64, day: i64) -> Option<i64> {
    // 1970-01-01 was a Thursday (5)
    days_from_civil(year, month, day).map(|days| (days + 4).rem_euclid(7) + 1)
}

/// The current year and month (1-12), in UTC.
// TODO: Java takes the default time zone
fn today() -> (i64, i64) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let days = secs.div_euclid(86400) + 719468;
    let era = days.div_euclid(146097);
    let doe = days - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    (year, month)
}

/// `DateFilterHelper.getDayOfWeek(String)`.
fn day_of_week_from_str(day: &str) -> Option<i64> {
    Some(match day.to_lowercase().as_str() {
        "do" | "domingo" => 1,
        "lu" | "lunes" => 2,
        "ma" | "martes" => 3,
        "mi" | "miércoles" => 4,
        "ju" | "jueves" => 5,
        "vi" | "viernes" => 6,
        "sa" | "sábado" => 7,
        _ => return None,
    })
}

/// `DateFilterHelper.getDayOfWeek(Calendar)`.
fn day_name(day_of_week: i64) -> &'static str {
    match day_of_week {
        1 => "domingo",
        2 => "lunes",
        3 => "martes",
        4 => "miércoles",
        5 => "jueves",
        6 => "viernes",
        7 => "sábado",
        _ => "",
    }
}

/// `DateFilterHelper.getMonth`.
fn month_from_name(month: &str) -> Option<i64> {
    let mon = month.to_lowercase();
    let starts = |x: &str| mon.starts_with(x);
    Some(if starts("en") {
        1
    } else if starts("fe") {
        2
    } else if starts("mar") || starts("mzo") {
        3
    } else if starts("ab") {
        4
    } else if starts("may") || starts("my") {
        5
    } else if starts("jun") || mon == "jn" {
        6
    } else if starts("jul") || mon == "jl" {
        7
    } else if starts("ag") {
        8
    } else if starts("se") {
        9
    } else if starts("oc") {
        10
    } else if starts("no") {
        11
    } else if starts("di") {
        12
    } else {
        return None;
    })
}

/// `StringUtils.isNumeric`.
fn is_numeric(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_numeric())
}

/// The month (1-12) of a token: a number, or a name (`trimSpecialCharacters` first, for `DateCheckFilter`).
fn month_from_str(s: &str, trim: bool) -> Option<i64> {
    if is_numeric(s) {
        return s.parse().ok();
    }
    let s: String = if trim {
        // `(?U)[^\p{Space}\p{Alnum}\p{Punct}]` is removed
        s.chars()
            .filter(|c| c.is_whitespace() || c.is_alphanumeric() || c.is_ascii_punctuation())
            .collect()
    } else {
        s.to_string()
    };
    month_from_name(&s)
}

/// `DAY_OF_MONTH_PATTERN` `(\d+).*`, else 0 (`getDayOfMonth` is not overridden).
fn day_from_str(s: &str) -> i64 {
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().unwrap_or(0)
}

/// `StringTools.preserveCase`.
fn preserve_case(input: &str, model: &str) -> String {
    let mut chars = model.chars();
    let capitalized = chars.next().map_or(false, char::is_uppercase)
        && chars.all(|c| !(c.is_alphabetic() && !c.is_lowercase()));
    if model.is_empty() {
        input.to_string()
    } else if capitalized {
        crate::utils::apply_to_first(&input.to_lowercase(), |c| c.to_uppercase().collect())
    } else if model.chars().all(|c| !(c.is_alphabetic() && c.is_lowercase())) {
        input.to_uppercase()
    } else {
        input.to_string()
    }
}

/// The token of pattern element `n` (1-based) as `getSkipCorrectedReference`: its last token, and its index in the
/// sentence.
fn element<'t>(input: &FilterInput<'_, 't>, n: usize) -> Option<(usize, &'t Token<'t>)> {
    let token = input
        .graph
        .try_by_id(GraphId(n))?
        .tokens(input.sentence)
        .next_back()?;
    let index = input.sentence.iter().position(|x| std::ptr::eq(x, token))?;
    Some((index, token))
}

fn text<'t>(token: &'t Token<'t>) -> &'t str {
    token.word().text().as_str()
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct DateCheck {
    pub(crate) week_day: usize,
    pub(crate) day: usize,
    pub(crate) month: usize,
    pub(crate) year: Option<usize>,
}

impl DateCheck {
    pub(super) fn apply(
        &self,
        input: &FilterInput,
        changes: &mut FilterChanges,
    ) -> Option<Vec<String>> {
        let sentence: Vec<&Token> = input.sentence.iter().collect();
        let (week_day_pos, week_day_token) = element(input, self.week_day)?;
        let week_day_str = text(week_day_token).replace('\u{ad}', "");
        let (day_pos, day_token) = element(input, self.day)?;
        let (_, month_token) = element(input, self.month)?;
        let year_token = match self.year {
            Some(n) => Some(element(input, n)?),
            None => None,
        };
        let day_str = text(day_token);

        let day_of_week_from_string = day_of_week_from_str(&week_day_str)?;
        let day = day_from_str(day_str);
        let month = month_from_str(text(month_token), true)?;
        let (current_year, _) = today();
        let year = match year_token {
            // `Integer.parseInt` throws: no match
            Some((_, token)) => text(token).parse().ok()?,
            None => current_year,
        };
        let day_of_week_from_date = day_of_week(year, month, day)?;
        if day_of_week_from_string == day_of_week_from_date {
            return None;
        }
        if day_of_week(current_year, month, day) == Some(day_of_week_from_string) {
            // the year is wrong (no year token: an exception in Java, no match)
            let (_, year_token) = year_token?;
            changes.message = "Este fecha no es correcta. ¿Se refería al año \"{currentYear}\"?"
                .replace("{currentYear}", &current_year.to_string());
            changes.span = Some((year_token.span().start(), year_token.span().end()));
            return Some(vec![current_year.to_string()]);
        }
        changes.message = changes
            .message
            .replace("{realDay}", day_name(day_of_week_from_date))
            .replace("{day}", day_name(day_of_week_from_string))
            .replace("{currentYear}", &current_year.to_string());
        let (start, end) = if week_day_pos < day_pos {
            (week_day_pos, day_pos)
        } else {
            (day_pos, week_day_pos)
        };
        changes.span = Some((sentence[start].span().start(), sentence[end].span().end()));
        let build = |replace: &dyn Fn(usize) -> Option<String>| {
            let mut suggestion = String::new();
            for (k, token) in sentence.iter().enumerate().take(end + 1).skip(start) {
                if k > start && token.has_space_before() {
                    suggestion.push(' ');
                }
                match replace(k) {
                    Some(x) => suggestion.push_str(&x),
                    None => suggestion.push_str(text(token)),
                }
            }
            suggestion
        };
        let mut replacements = Vec::new();
        let first = build(&|k| {
            (k == week_day_pos).then(|| preserve_case(day_name(day_of_week_from_date), &week_day_str))
        });
        if !first.is_empty() {
            replacements.push(first);
        }
        // `findNewDayOfMonth`
        let corrected = (1..7).find_map(|difference| {
            if day - difference > 0
                && day_of_week(year, month, day - difference) == Some(day_of_week_from_string)
            {
                return Some(day - difference);
            }
            if day + difference < 32
                && day_of_week(year, month, day + difference) == Some(day_of_week_from_string)
            {
                return Some(day + difference);
            }
            None
        });
        if let Some(corrected) = corrected {
            let second = build(&|k| (k == day_pos).then(|| corrected.to_string()));
            if !second.is_empty() {
                replacements.push(second);
            }
        }
        Some(replacements)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct NewYearDate {
    pub(crate) year: GraphId,
    pub(crate) month: GraphId,
    pub(crate) day: GraphId,
}

impl NewYearDate {
    /// Only in January, for a date (not in December) of the year before: probably the year has not been updated.
    pub(super) fn apply(
        &self,
        input: &FilterInput,
        replacements: Vec<String>,
        changes: &mut FilterChanges,
    ) -> Option<Vec<String>> {
        let arg = |id: GraphId| -> Option<&str> {
            Some(text(input.graph.try_by_id(id)?.tokens(input.sentence).next_back()?))
        };
        let year: i64 = arg(self.year)?.parse().ok()?;
        let month = month_from_str(&arg(self.month)?.replace('\u{ad}', ""), false)?;
        let day = day_from_str(&arg(self.day)?.replace('\u{ad}', ""));
        days_from_civil(year, month, day)?;
        let (current_year, current_month) = today();
        if current_month == 1 && month != 12 && year + 1 == current_year {
            changes.message = changes
                .message
                .replace("{year}", &year.to_string())
                .replace("{realYear}", &current_year.to_string());
            Some(replacements)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar() {
        // 7 October 2014 was a Tuesday
        assert_eq!(day_of_week(2014, 10, 7), Some(3));
        assert_eq!(day_of_week(2000, 2, 29), Some(3));
        assert_eq!(day_of_week(2001, 2, 29), None);
        assert_eq!(days_from_civil(1970, 1, 1), Some(0));
        assert!(today().0 >= 2026);
        assert_eq!(month_from_str("octubre", true), Some(10));
        assert_eq!(preserve_case("martes", "Lunes"), "Martes");
    }
}
