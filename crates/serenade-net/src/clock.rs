use std::time::{Duration, SystemTime};

use reqwest::header::HeaderValue;

#[derive(Debug, Default)]
pub struct Clock {
    difference: Difference,
}

#[derive(Clone, Copy, Debug, Default)]
enum Difference {
    #[default]
    Unknown,
    Behind(Duration),
    Ahead(Duration),
}

impl Clock {
    pub fn hear(&mut self, date: &HeaderValue, here: SystemTime) {
        let Some(there) = date
            .to_str()
            .ok()
            .and_then(|date| httpdate::parse_http_date(date).ok())
        else {
            return;
        };
        self.difference = match there.duration_since(here) {
            Ok(behind) => Difference::Behind(behind),
            Err(ahead) => Difference::Ahead(ahead.duration()),
        };
    }

    pub fn now(&self, here: SystemTime) -> SystemTime {
        let there = match self.difference {
            Difference::Unknown => None,
            Difference::Behind(by) => here.checked_add(by),
            Difference::Ahead(by) => here.checked_sub(by),
        };
        there.unwrap_or(here)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_servers_time_replaces_a_wrong_clock() {
        let there = SystemTime::UNIX_EPOCH + Duration::from_secs(1_767_225_600);
        let date = HeaderValue::from_str(&httpdate::fmt_http_date(there)).unwrap();
        let day = Duration::from_hours(24);
        for here in [there - 400 * day, there, there + 400 * day] {
            let mut clock = Clock::default();
            assert_eq!(clock.now(here), here);
            clock.hear(&date, here);
            assert_eq!(clock.now(here), there);
            assert_eq!(clock.now(here + day), there + day);
        }
    }

    #[test]
    fn an_unreadable_date_changes_nothing() {
        let mut clock = Clock::default();
        clock.hear(&HeaderValue::from_static("soon"), SystemTime::now());
        let here = SystemTime::now();
        assert_eq!(clock.now(here), here);
    }
}
