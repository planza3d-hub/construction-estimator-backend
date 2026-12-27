//! The rules, without database or network: phone numbers, when a call or
//! message is allowed, how warm a lead is, and templates with fields.

use chrono::{DateTime, Datelike, Duration, FixedOffset, NaiveTime, TimeZone, Timelike, Utc};
use serde::{Deserialize, Serialize};

pub fn india() -> FixedOffset {
    FixedOffset::east_opt(5 * 3600 + 1800).expect("valid offset")
}

/// `+919876543210` from any usual way of writing it. Indian numbers may leave
/// out the country; others need `+` or `00`.
pub fn phone(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.chars().any(|c| c.is_alphabetic()) {
        return None;
    }
    let abroad = raw.starts_with('+') || raw.starts_with("00");
    let d: String = raw.chars().filter(char::is_ascii_digit).collect();
    let d = d.trim_start_matches('0');
    let indian = |n: &str| n.len() == 10 && n.starts_with(['6', '7', '8', '9']);
    if indian(d) && !raw.starts_with('+') {
        return Some(format!("+91{d}"));
    }
    if let Some(n) = d.strip_prefix("91")
        && n.len() == 10
    {
        return indian(n).then(|| format!("+{d}"));
    }
    (abroad && (8..=15).contains(&d.len())).then(|| format!("+{d}"))
}

/// What the company sets for calls and messages. Everything automatic is off
/// until somebody switches it on.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub company: String,
    pub agent_name: String,
    pub company_phone: String,
    pub website: String,
    pub address: String,
    pub services: String,
    pub cities: String,
    pub price_note: String,
    pub language: String,
    /// Drawn into every picture and video.
    pub logo: Option<uuid::Uuid>,
    pub brand_color: String,
    pub brand_accent: String,
    pub rera: String,
    pub team: Vec<Member>,
    /// Give each new lead to the next person of the team.
    pub share_leads: bool,

    /// The company has declared automated calls to its phone operator.
    pub calls_declared: bool,
    pub auto_call: bool,
    pub call_after_minutes: i64,
    pub call_from: String,
    pub call_to: String,
    pub call_days: Vec<u32>,
    pub call_tries: i32,
    pub retry_hours: i64,
    pub calls_at_once: i64,
    /// An enquiry allows calls for this many days; later only with consent.
    pub enquiry_days: i64,

    pub auto_welcome: bool,
    pub welcome_template: Option<uuid::Uuid>,
    pub auto_missed: bool,
    pub missed_template: Option<uuid::Uuid>,
    pub auto_visit: bool,
    pub visit_template: Option<uuid::Uuid>,
    pub auto_sequence: bool,
    pub sequence: Vec<Step>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Member {
    pub name: String,
    #[serde(default)]
    pub phone: String,
}

/// One message to a lead that has not answered yet.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    pub after_days: i64,
    pub template: Option<uuid::Uuid>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            company: String::new(),
            agent_name: "Asha".into(),
            company_phone: String::new(),
            website: String::new(),
            address: String::new(),
            services: "House construction, interiors and renovation".into(),
            cities: String::new(),
            price_note: String::new(),
            language: "Hindi".into(),
            logo: None,
            brand_color: "#17384f".into(),
            brand_accent: "#f2b33d".into(),
            rera: String::new(),
            team: vec![],
            share_leads: false,
            calls_declared: false,
            auto_call: false,
            call_after_minutes: 5,
            call_from: "10:00".into(),
            call_to: "19:00".into(),
            call_days: vec![1, 2, 3, 4, 5, 6],
            call_tries: 3,
            retry_hours: 4,
            calls_at_once: 2,
            enquiry_days: 7,
            auto_welcome: false,
            welcome_template: None,
            auto_missed: false,
            missed_template: None,
            auto_visit: false,
            visit_template: None,
            auto_sequence: false,
            sequence: vec![Step { after_days: 1, template: None }, Step { after_days: 3, template: None }, Step { after_days: 7, template: None }],
        }
    }
}

pub const LANGUAGES: [&str; 12] = ["Hindi", "English", "Kannada", "Tamil", "Telugu", "Malayalam", "Marathi", "Gujarati", "Bengali", "Punjabi", "Odia", "Assamese"];

fn clock(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s, "%H:%M").ok()
}

impl Settings {
    pub fn check(&self) -> Result<(), String> {
        let (Some(a), Some(b)) = (clock(&self.call_from), clock(&self.call_to)) else {
            return Err("Write the calling hours like 10:00 and 19:00.".into());
        };
        if a >= b {
            return Err("Calling hours must end after they start.".into());
        }
        // Nobody wants a machine at the phone early or late, whatever is set.
        if a.hour() < 9 || b > NaiveTime::from_hms_opt(21, 0, 0).expect("valid") {
            return Err("Automatic calls are possible between 09:00 and 21:00 only.".into());
        }
        if self.call_days.is_empty() || self.call_days.iter().any(|d| !(1..=7).contains(d)) {
            return Err("Choose at least one day for calls.".into());
        }
        if !(1..=5).contains(&self.call_tries) {
            return Err("Tries for one lead can be 1 to 5.".into());
        }
        if !(1..=72).contains(&self.retry_hours) || !(0..=1440).contains(&self.call_after_minutes) || !(1..=50).contains(&self.calls_at_once) || !(1..=30).contains(&self.enquiry_days) {
            return Err("One of the calling numbers is out of range.".into());
        }
        if !LANGUAGES.contains(&self.language.as_str()) {
            return Err("Choose a language from the list.".into());
        }
        if self.sequence.len() > 8 || self.sequence.iter().any(|s| !(1..=90).contains(&s.after_days)) || self.sequence.windows(2).any(|w| w[0].after_days >= w[1].after_days) {
            return Err("Follow-up messages need rising days between 1 and 90.".into());
        }
        let hex = |c: &str| c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit());
        if !hex(&self.brand_color) || !hex(&self.brand_accent) || self.rera.chars().count() > 120 {
            return Err("One of the company colours or the RERA number is not valid.".into());
        }
        if self.team.iter().any(|m| m.name.trim().is_empty()) {
            return Err("Every team member needs a name.".into());
        }
        if self.auto_call && !self.calls_declared {
            return Err("Confirm first that your phone operator knows about the automated calls.".into());
        }
        if self.company.trim().is_empty() && (self.auto_call || self.auto_welcome || self.auto_missed || self.auto_visit || self.auto_sequence) {
            return Err("Enter your company name first: calls and messages introduce you with it.".into());
        }
        for (on, t, what) in [(self.auto_welcome, self.welcome_template, "welcome"), (self.auto_missed, self.missed_template, "missed-call"), (self.auto_visit, self.visit_template, "site-visit")] {
            if on && t.is_none() {
                return Err(format!("Choose the template for the {what} message."));
            }
        }
        if self.auto_sequence && !self.sequence.iter().any(|s| s.template.is_some()) {
            return Err("Choose a template for at least one follow-up message.".into());
        }
        Ok(())
    }

    /// `at` itself when calls are allowed then, otherwise the next opening.
    pub fn next_call_time(&self, at: DateTime<Utc>) -> DateTime<Utc> {
        let (Some(from), Some(to)) = (clock(&self.call_from), clock(&self.call_to)) else { return at };
        let local = at.with_timezone(&india());
        for day in 0..8 {
            let date = local.date_naive() + Duration::days(day);
            if !self.call_days.contains(&date.weekday().number_from_monday()) {
                continue;
            }
            let open = |t| india().from_local_datetime(&date.and_time(t)).single();
            let (Some(a), Some(b)) = (open(from), open(to)) else { continue };
            if local < b {
                return local.max(a).with_timezone(&Utc);
            }
        }
        at + Duration::days(1)
    }

    pub fn may_call_now(&self, at: DateTime<Utc>) -> bool {
        self.next_call_time(at) == at
    }
}

/// What decides whether a lead may be contacted.
#[derive(Debug, Clone)]
pub struct Contact {
    pub phone: Option<String>,
    pub enquired_at: DateTime<Utc>,
    /// They came to us; false for people from a list or typed in by the team.
    pub came: bool,
    pub consent: bool,
    pub do_not_contact: bool,
    pub sample: bool,
    pub stage: String,
}

/// None: allowed. Otherwise the reason in words for the user.
pub fn blocked(c: &Contact, s: &Settings, now: DateTime<Utc>) -> Option<&'static str> {
    if c.sample {
        return Some("This is an example lead. Nothing is sent and nobody is called.");
    }
    if c.do_not_contact {
        return Some("This person asked not to be contacted.");
    }
    if c.phone.is_none() {
        return Some("There is no phone number for this lead.");
    }
    if !c.consent && !c.came {
        return Some("This person did not enquire with you. Ask for permission first and tick \"Agreed to be contacted\".");
    }
    if !c.consent && now - c.enquired_at > Duration::days(s.enquiry_days) {
        return Some("The enquiry is too old for an automatic call or message. Ask for permission first and tick \"Agreed to be contacted\".");
    }
    None
}

/// WhatsApp allows free text only within 24 hours of the customer's last message.
pub fn window_open(last_reply: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    last_reply.is_some_and(|t| now - t < Duration::hours(24))
}

/// Words with which people end messages.
pub fn wants_stop(text: &str) -> bool {
    let t = text.trim().trim_matches(['.', '!', '"']).to_lowercase();
    matches!(t.as_str(), "stop" | "unsubscribe" | "stop messages" | "don't message" | "dont message" | "do not contact" | "बंद करो" | "बंद करें" | "ನಿಲ್ಲಿಸಿ")
}

/// Rupees from the way people write a budget: "50 lakh", "1.2 Cr", "40-50 L".
pub fn rupees(text: &str) -> Option<f64> {
    let t = text.to_lowercase().replace(',', "").replace('_', " ");
    let start = t.find(|c: char| c.is_ascii_digit())?;
    let rest = &t[start..];
    let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
    let n: f64 = rest[..end].trim_end_matches('.').parse().ok()?;
    let has = |words: &[&str]| rest.split(|c: char| !c.is_alphabetic()).any(|w| words.contains(&w));
    // the unit may stand after the second number of a range
    let unit = if has(&["lakh", "lakhs", "lac", "lacs", "l", "लाख"]) {
        1e5
    } else if has(&["crore", "crores", "cr", "करोड़"]) {
        1e7
    } else if has(&["k", "thousand"]) {
        1e3
    } else {
        1.0
    };
    let v = n * unit;
    // a bare small number says nothing certain
    (1e4..=1e11).contains(&v).then_some(v)
}

/// The usual facts out of the answers of any form.
#[derive(Debug, Default, PartialEq)]
pub struct Person {
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub city: Option<String>,
    pub requirement: Option<String>,
    pub budget: Option<f64>,
}

pub fn person(answers: &serde_json::Map<String, serde_json::Value>) -> Person {
    let all: Vec<(String, String)> = answers
        .iter()
        .filter_map(|(k, v)| {
            let v = v.as_str().map(str::to_string).or_else(|| v.as_number().map(|n| n.to_string()))?;
            let v: String = v.trim().chars().take(500).collect();
            (!v.is_empty()).then(|| (k.to_lowercase().replace([' ', '-'], "_"), v))
        })
        .collect();
    let exact = |names: &[&str]| names.iter().find_map(|n| all.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone()));
    let part = |names: &[&str]| all.iter().find(|(k, _)| names.iter().any(|n| k.contains(n))).map(|(_, v)| v.clone());
    let both = [exact(&["first_name"]), exact(&["last_name"])].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let name = exact(&["full_name", "name", "your_name", "customer_name"]).or(Some(both).filter(|b| !b.is_empty())).unwrap_or_default();
    Person {
        name,
        phone: all.iter().filter(|(k, _)| ["phone", "mobile", "whatsapp", "contact"].iter().any(|n| k.contains(n))).find_map(|(_, v)| phone(v)),
        email: part(&["email", "e_mail"]).filter(|e| e.contains('@')),
        city: exact(&["city"]).or_else(|| part(&["city", "location", "area_name", "where"])),
        requirement: part(&["require", "looking", "project", "type_of", "service", "message", "interest", "bhk", "plan_to", "what"]).map(|r| r.replace('_', " ")),
        budget: part(&["budget"]).and_then(|b| rupees(&b)),
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Heat {
    pub has_phone: bool,
    pub budget: Option<f64>,
    pub requirement: bool,
    pub city: bool,
    pub replied: bool,
    pub talked: bool,
    pub outcome: Option<String>,
    pub site_visit: bool,
    pub quoted: bool,
    pub no_answers: i64,
    pub days_quiet: i64,
    pub do_not_contact: bool,
}

/// 0 to 100 with the reasons, so a salesperson can see why.
pub fn score(h: &Heat) -> (i32, Vec<&'static str>) {
    let mut n = 20;
    let mut why = vec![];
    let mut add = |on: bool, points: i32, text: &'static str| {
        if on {
            n += points;
            why.push(text);
        }
    };
    add(h.requirement, 8, "Told what they need");
    add(h.city, 4, "City is known");
    add(h.budget.is_some(), 12, "Shared a budget");
    add(h.replied, 14, "Replied on WhatsApp");
    add(h.talked, 12, "Spoke on the phone");
    match h.outcome.as_deref() {
        Some("site_visit") => add(true, 22, "Wants a site visit"),
        Some("interested") => add(true, 16, "Said they are interested"),
        Some("call_back") => add(true, 6, "Asked to be called again"),
        Some("not_interested") => add(true, -45, "Said they are not interested"),
        Some("wrong_number") => add(true, -50, "Wrong number"),
        _ => {}
    }
    add(h.site_visit, 14, "Site visit is fixed");
    add(h.quoted, 8, "Has a quotation");
    add(!h.has_phone, -15, "No phone number");
    add(h.no_answers >= 2 && !h.talked, -10, "Does not pick up");
    add(h.days_quiet >= 7, -12, "Quiet for a week or more");
    if h.do_not_contact {
        return (0, vec!["Asked not to be contacted"]);
    }
    (n.clamp(0, 100), why)
}

// ── templates ──

/// Fields a template may use, with an example WhatsApp's reviewers see.
pub const FIELDS: [(&str, &str); 12] = [
    ("name", "Ramesh"),
    ("company", "Shree Constructions"),
    ("requirement", "a 3 BHK house"),
    ("city", "Bengaluru"),
    ("agent", "Priya"),
    ("phone", "+91 80000 00000"),
    ("website", "www.example.com"),
    ("address", "12 MG Road, Bengaluru"),
    ("visit_time", "Saturday 14 March, 11:00 am"),
    ("amount", "₹48,50,000"),
    ("offer", "free 3D design with every house booked this month"),
    ("project", "Green Villa"),
];

/// Text and field names in order: `Hello {{name}}` → ["Hello ", name].
fn pieces(body: &str) -> Result<Vec<(&str, Option<&str>)>, String> {
    let mut out = vec![];
    let mut rest = body;
    while let Some(i) = rest.find("{{") {
        let Some(j) = rest[i..].find("}}") else { return Err("A field is missing its closing }}.".into()) };
        let f = rest[i + 2..i + j].trim();
        if !FIELDS.iter().any(|(k, _)| *k == f) {
            return Err(format!("\"{f}\" is not a known field."));
        }
        out.push((&rest[..i], Some(f)));
        rest = &rest[i + j + 2..];
    }
    out.push((rest, None));
    Ok(out)
}

pub fn fill(body: &str, value: impl Fn(&str) -> String) -> Result<String, String> {
    Ok(pieces(body)?.into_iter().map(|(t, f)| format!("{t}{}", f.map(&value).unwrap_or_default())).collect())
}

/// Fields in the order they appear, each time they appear.
pub fn fields(body: &str) -> Result<Vec<&str>, String> {
    Ok(pieces(body)?.into_iter().filter_map(|(_, f)| f).collect())
}

/// The body as WhatsApp wants it, `{{1}} {{2}} …`, and an example for each.
pub fn numbered(body: &str) -> Result<(String, Vec<&'static str>), String> {
    let mut n = 0;
    let mut examples = vec![];
    let text = pieces(body)?
        .into_iter()
        .map(|(t, f)| match f {
            Some(f) => {
                n += 1;
                examples.push(FIELDS.iter().find(|(k, _)| *k == f).map(|x| x.1).unwrap_or(""));
                format!("{t}{{{{{n}}}}}")
            }
            None => t.to_string(),
        })
        .collect();
    Ok((text, examples))
}

/// What WhatsApp would refuse, said before sending it there.
pub fn check_whatsapp(name: &str, body: &str, footer: &str, category: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 512 || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        return Err("The WhatsApp name may have only small letters, numbers and _.".into());
    }
    if !matches!(category, "MARKETING" | "UTILITY") {
        return Err("Choose Marketing or Service as the kind of message.".into());
    }
    let n = body.chars().count();
    if n == 0 || n > 1024 {
        return Err("The message must have 1 to 1024 characters.".into());
    }
    if footer.chars().count() > 60 {
        return Err("The last line can have at most 60 characters.".into());
    }
    let t = body.trim();
    if t.starts_with("{{") || t.ends_with("}}") {
        return Err("WhatsApp does not accept a field as the very first or very last word. Add a word or a full stop.".into());
    }
    fields(body).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn phones() {
        for ok in ["9876543210", "098765 43210", "+91 98765-43210", "919876543210", "0091 9876543210", "(+91) 98765 43210"] {
            assert_eq!(phone(ok).as_deref(), Some("+919876543210"), "{ok}");
        }
        assert_eq!(phone("+971 50 123 4567").as_deref(), Some("+971501234567"));
        for bad in ["", "12345", "1234567890", "+91 1234567890", "call me", "98765432101234567"] {
            assert_eq!(phone(bad), None, "{bad}");
        }
    }

    #[test]
    fn calling_hours_are_indian_time() {
        let s = Settings::default(); // Mon–Sat 10–19
        let ok = at("2026-12-28T05:00:00Z"); // Monday 10:30
        assert!(s.may_call_now(ok));
        assert_eq!(s.next_call_time(at("2026-12-28T03:00:00Z")), at("2026-12-28T04:30:00Z")); // 08:30 → 10:00
        assert_eq!(s.next_call_time(at("2026-12-28T14:00:00Z")), at("2026-12-29T04:30:00Z")); // 19:30 → tomorrow
        assert_eq!(s.next_call_time(at("2026-12-27T06:00:00Z")), at("2026-12-28T04:30:00Z")); // Sunday → Monday
        assert!(!s.may_call_now(at("2026-12-28T13:30:00Z"))); // 19:00 sharp is closed
    }

    #[test]
    fn who_may_be_contacted() {
        let s = Settings::default();
        let now = at("2026-12-28T05:00:00Z");
        let c = Contact { phone: Some("+919876543210".into()), enquired_at: now - Duration::days(2), came: true, consent: false, do_not_contact: false, sample: false, stage: "new".into() };
        assert_eq!(blocked(&c, &s, now), None);
        assert!(blocked(&Contact { enquired_at: now - Duration::days(8), ..c.clone() }, &s, now).is_some());
        assert_eq!(blocked(&Contact { enquired_at: now - Duration::days(80), consent: true, ..c.clone() }, &s, now), None);
        for no in [Contact { sample: true, ..c.clone() }, Contact { came: false, ..c.clone() }, Contact { do_not_contact: true, consent: true, ..c.clone() }, Contact { phone: None, ..c.clone() }] {
            assert!(blocked(&no, &s, now).is_some());
        }
        assert!(window_open(Some(now - Duration::hours(23)), now) && !window_open(Some(now - Duration::hours(24)), now) && !window_open(None, now));
        assert!(wants_stop(" STOP. ") && !wants_stop("Stop by our office tomorrow"));
    }

    #[test]
    fn settings_guard() {
        let ok = Settings { company: "A".into(), ..Default::default() };
        assert!(ok.check().is_ok());
        assert!(Settings { auto_call: true, ..ok.clone() }.check().is_err());
        assert!(Settings { auto_call: true, calls_declared: true, ..ok.clone() }.check().is_ok());
        assert!(Settings { call_from: "06:00".into(), ..ok.clone() }.check().is_err());
        assert!(Settings { call_to: "21:30".into(), ..ok.clone() }.check().is_err());
        assert!(Settings { auto_welcome: true, ..ok.clone() }.check().is_err());
        // settings saved by an older version keep working
        let old: Settings = serde_json::from_str(r#"{"company":"X"}"#).unwrap();
        assert_eq!((old.company.as_str(), old.call_tries), ("X", 3));
    }

    #[test]
    fn money_and_forms() {
        for (t, want) in [("50 lakh", 5e6), ("40-50 L", 4e6), ("1.2 Cr", 1.2e7), ("₹35,00,000", 3.5e6), ("50_lakhs_to_80_lakhs", 5e6), ("above 1 crore", 1e7)] {
            assert_eq!(rupees(t), Some(want), "{t}");
        }
        assert_eq!((rupees("not decided"), rupees("50")), (None, None));
        let a = serde_json::json!({ "Full Name": "Asha R", "phone_number": "9876543210", "what_are_you_looking_for?": "3_bhk_house", "Your budget": "60 lakh", "city": "Mysuru" });
        let p = person(a.as_object().unwrap());
        assert_eq!((p.name.as_str(), p.phone.as_deref(), p.requirement.as_deref(), p.budget, p.city.as_deref()), ("Asha R", Some("+919876543210"), Some("3 bhk house"), Some(6e6), Some("Mysuru")));
    }

    #[test]
    fn scores() {
        let cold = score(&Heat { has_phone: true, ..Default::default() }).0;
        let warm = score(&Heat { has_phone: true, budget: Some(5e6), requirement: true, replied: true, ..Default::default() }).0;
        let hot = score(&Heat { has_phone: true, budget: Some(5e6), requirement: true, city: true, replied: true, talked: true, outcome: Some("site_visit".into()), site_visit: true, ..Default::default() }).0;
        assert!(cold < warm && warm < hot && hot >= 90, "{cold} {warm} {hot}");
        assert!(score(&Heat { has_phone: true, talked: true, outcome: Some("not_interested".into()), ..Default::default() }).0 < 10);
        assert_eq!(score(&Heat { do_not_contact: true, replied: true, ..Default::default() }).0, 0);
    }

    #[test]
    fn templates() {
        let b = "Hi {{name}}, {{ company }} here. {{name}}?";
        assert_eq!(fields(b).unwrap(), ["name", "company", "name"]);
        assert_eq!(fill(b, |f| f.to_uppercase()).unwrap(), "Hi NAME, COMPANY here. NAME?");
        let (t, ex) = numbered(b).unwrap();
        assert_eq!((t.as_str(), ex.len()), ("Hi {{1}}, {{2}} here. {{3}}?", 3));
        assert!(fields("Hi {{nmae}}").is_err() && fields("Hi {{name").is_err());
        assert!(check_whatsapp("welcome_1", b, "", "UTILITY").is_ok());
        assert!(check_whatsapp("Welcome 1", b, "", "UTILITY").is_err());
        assert!(check_whatsapp("a", "Thanks {{name}}", "", "UTILITY").is_err());
        assert!(check_whatsapp("a", "{{name}}, hello", "", "UTILITY").is_err());
    }
}
