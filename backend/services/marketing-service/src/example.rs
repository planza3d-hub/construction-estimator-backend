//! Example data to look around before an account is connected. Every row is
//! marked `sample`, the phone numbers cannot exist, and nothing is ever sent.

use chrono::{Datelike, Duration, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::rules::india;
use crate::store::Db;

/// Always the same "random" numbers.
struct Dice(u64);
impl Dice {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

const CAMPAIGNS: [(&str, &str, bool, &str, &[(&str, f64)]); 5] = [
    ("meta", "Build your own house – lead form", true, "OUTCOME_LEADS", &[("facebook", 620.0), ("instagram", 540.0)]),
    ("meta", "Modular kitchen offer", true, "OUTCOME_LEADS", &[("facebook", 210.0), ("instagram", 480.0)]),
    ("google", "3D home walkthrough – video", true, "VIDEO", &[("youtube", 560.0)]),
    ("google", "House construction – search", true, "SEARCH", &[("google", 690.0)]),
    ("meta", "Renovation before the rains", false, "OUTCOME_LEADS", &[("facebook", 260.0)]),
];

/// name, city, wish, budget in lakh, source, campaign, stage, days ago, call outcome, deal in lakh
type Person = (&'static str, &'static str, &'static str, f64, &'static str, Option<usize>, &'static str, i64, &'static str, f64);
const PEOPLE: [Person; 26] = [
    ("Ravi Kumar", "Bengaluru", "3 BHK house on a 30 x 40 plot", 65.0, "facebook", Some(0), "new", 0, "", 0.0),
    ("Sneha Patil", "Pune", "Modular kitchen", 4.0, "instagram", Some(1), "new", 0, "", 0.0),
    ("Imran Shaikh", "Mumbai", "2 BHK interiors", 12.0, "youtube", Some(2), "new", 1, "", 0.0),
    ("Lakshmi Narayan", "Mysuru", "Duplex house", 90.0, "google", Some(3), "contacted", 1, "no_answer", 0.0),
    ("Arjun Reddy", "Hyderabad", "Villa with garden", 180.0, "instagram", Some(0), "qualified", 2, "interested", 0.0),
    ("Meena Iyer", "Chennai", "Renovation of an old house", 25.0, "website", None, "contacted", 2, "call_back", 0.0),
    ("Harpreet Singh", "Chandigarh", "House construction, ground and two floors", 110.0, "facebook", Some(0), "site_visit", 3, "site_visit", 0.0),
    ("Farah Khan", "Bengaluru", "Wardrobes and living room", 9.0, "instagram", Some(1), "qualified", 4, "interested", 0.0),
    ("Suresh Gowda", "Tumakuru", "Farm house", 55.0, "google", Some(3), "site_visit", 5, "site_visit", 0.0),
    ("Anita Desai", "Ahmedabad", "3 BHK interiors", 18.0, "youtube", Some(2), "contacted", 5, "no_answer", 0.0),
    ("Vikram Joshi", "Pune", "Bungalow", 140.0, "referral", None, "quoted", 7, "site_visit", 132.0),
    ("Priya Menon", "Kochi", "Modular kitchen", 5.0, "facebook", Some(1), "lost", 8, "not_interested", 0.0),
    ("Rahul Verma", "Lucknow", "2 floor house", 48.0, "facebook", Some(0), "contacted", 9, "", 0.0),
    ("Deepa Shetty", "Mangaluru", "House construction", 75.0, "youtube", Some(2), "quoted", 11, "interested", 72.5),
    ("Mohammed Ali", "Hyderabad", "Shop and house above", 95.0, "google", Some(3), "qualified", 12, "interested", 0.0),
    ("Kavita Rao", "Bengaluru", "Interiors for a new flat", 14.0, "instagram", Some(1), "won", 15, "site_visit", 13.2),
    ("Sanjay Gupta", "Delhi", "Renovation of two bathrooms", 6.0, "facebook", Some(4), "lost", 17, "not_interested", 0.0),
    ("Nisha Agarwal", "Jaipur", "3 BHK house", 60.0, "facebook", Some(0), "won", 21, "site_visit", 58.4),
    ("Prakash Hegde", "Hubballi", "House construction", 52.0, "website", None, "contacted", 19, "call_back", 0.0),
    ("Divya Krishnan", "Coimbatore", "Modular kitchen and wardrobes", 8.0, "instagram", Some(1), "quoted", 20, "interested", 7.8),
    ("Rohit Malhotra", "Gurugram", "Terrace room", 11.0, "google", Some(3), "lost", 24, "wrong_number", 0.0),
    ("Asha Bhat", "Bengaluru", "Duplex house", 85.0, "youtube", Some(2), "qualified", 26, "interested", 0.0),
    ("Ganesh Pillai", "Kochi", "Renovation", 20.0, "facebook", Some(4), "contacted", 36, "no_answer", 0.0),
    ("Tara Bose", "Kolkata", "2 BHK interiors", 10.0, "instagram", Some(1), "won", 41, "interested", 9.6),
    ("Naveen Kulkarni", "Belagavi", "House construction", 58.0, "facebook", Some(0), "lost", 44, "not_interested", 0.0),
    ("Shalini Nair", "Bengaluru", "Villa", 210.0, "google", Some(3), "quoted", 48, "site_visit", 196.0),
];

fn talk(name: &str, wish: &str, city: &str, outcome: &str) -> (Vec<(&'static str, String)>, String) {
    let first = name.split(' ').next().unwrap_or(name);
    let mut t = vec![
        ("agent", format!("Hello, am I speaking with {first}? I am Asha, the automated assistant of the company. You had enquired about: {wish}. Is this a good time?")),
    ];
    let summary = match outcome {
        "site_visit" => {
            t.extend([
                ("customer", format!("Yes, please go on. We have the plot in {city} already.")),
                ("agent", "Very good. When would you like to start?".into()),
                ("customer", "In about three months. First we want to see your work.".into()),
                ("agent", "Of course. Would Saturday at 11 in the morning suit you for a site visit?".into()),
                ("customer", "Saturday 11 is fine. My wife will also come.".into()),
                ("agent", "Done. You will get the address on WhatsApp. Thank you and see you on Saturday.".into()),
            ]);
            format!("{first} has the plot in {city} and wants to start in about three months. A site visit is agreed for Saturday, 11 am, two people.")
        }
        "interested" => {
            t.extend([
                ("customer", "Yes. What will it cost roughly?".into()),
                ("agent", "Our team prepares a list of material and cost for you first. May I ask for your rough budget?".into()),
                ("customer", "We have a budget, but I want to compare two or three companies.".into()),
                ("agent", "That is sensible. Shall we send you a first estimate?".into()),
                ("customer", "Yes, send it on WhatsApp.".into()),
            ]);
            format!("{first} is interested and compares two or three companies. Wants a first estimate on WhatsApp.")
        }
        "call_back" => {
            t.extend([("customer", "I am driving now, call me in the evening.".into()), ("agent", "Of course, I will call you again in the evening. Drive safely.".into())]);
            format!("{first} was driving and asked for a call in the evening.")
        }
        "not_interested" => {
            t.extend([("customer", "We have already given the work to someone else.".into()), ("agent", "Understood, thank you for telling me. All the best for your home.".into())]);
            format!("{first} has already given the work to another company.")
        }
        _ => {
            t.extend([("customer", "Wrong number, I did not enquire about anything.".into()), ("agent", "I am sorry for the disturbance. We will remove this number.".into())]);
            "This number belongs to someone else.".into()
        }
    };
    (t, summary)
}

pub async fn load(db: &PgPool) -> Db<()> {
    let now = Utc::now();
    let today = now.with_timezone(&india()).date_naive();
    let mut dice = Dice(42);
    let mut tx = db.begin().await?;
    let mut campaigns = vec![];
    for (i, (source, name, active, objective, platforms)) in CAMPAIGNS.iter().enumerate() {
        let id = Uuid::new_v4();
        campaigns.push(id);
        sqlx::query("INSERT INTO mkt_campaigns (id, source, external_id, name, active, objective, sample) VALUES ($1, $2, $3, $4, $5, $6, TRUE)").bind(id).bind(source).bind(format!("example-{i}")).bind(name).bind(active).bind(objective).execute(&mut *tx).await?;
        for (platform, budget) in *platforms {
            for back in 0..62i64 {
                if !active && back < 24 {
                    continue;
                }
                let weekend = if back % 7 < 2 { 1.25 } else { 1.0 };
                let spend = budget * 0.4 * weekend * (0.8 + dice.next(40) as f64 / 100.0);
                let shown = (spend * (5.0 + dice.next(30) as f64 / 10.0)) as i64;
                let clicks = (shown as f64 * (0.012 + dice.next(10) as f64 / 1000.0)) as i64;
                // the same people as in the list, so that all pages agree
                let leads = PEOPLE.iter().filter(|p| p.5 == Some(i) && p.4 == *platform && p.7 == back).count() as i64;
                let views = if *platform == "youtube" { shown / 3 } else { shown / 9 };
                sqlx::query("INSERT INTO mkt_ad_days (campaign_id, day, platform, spend, impressions, clicks, views, leads) VALUES ($1, $2, $3, $4::float8::numeric, $5, $6, $7, $8)")
                    .bind(id).bind(today - Duration::days(back)).bind(platform).bind(spend).bind(shown).bind(clicks).bind(views).bind(leads)
                    .execute(&mut *tx).await?;
            }
        }
    }
    for (i, (name, city, wish, budget, source, campaign, stage, days, outcome, deal)) in PEOPLE.iter().enumerate() {
        let id = Uuid::new_v4();
        let fresh = *stage == "new";
        // earlier enquiries came during the day, when the assistant may call
        let daytime = (today - Duration::days(*days)).and_hms_opt(10, 5, 0).and_then(|d| d.and_local_timezone(india()).single()).map(|d| d.with_timezone(&Utc) + Duration::minutes(dice.next(480) as i64));
        let at = match daytime {
            Some(d) if *days > 0 => d,
            _ => now - Duration::minutes(25 + dice.next(180) as i64),
        };
        let replied = matches!(*stage, "qualified" | "site_visit" | "quoted" | "won");
        let visit = (*stage == "site_visit").then(|| (1..8).map(|d| today + Duration::days(d)).find(|d| d.weekday() == chrono::Weekday::Sat).unwrap_or(today).and_hms_opt(11, 0, 0)).flatten().and_then(|d| d.and_local_timezone(india()).single()).map(|d| d.with_timezone(&Utc));
        let follow = match *stage {
            "quoted" => Some(now - Duration::hours(20)),
            "contacted" if *outcome == "call_back" => Some(now + Duration::hours(4)),
            "qualified" => Some(now + Duration::days(1)),
            _ => None,
        };
        let touched = (!fresh).then(|| at + Duration::minutes(6));
        sqlx::query(
            "INSERT INTO mkt_leads (id, name, phone, city, requirement, budget, source, campaign_id, stage, deal_value, owner, language, enquired_at, created_at, follow_up_at, follow_up_note, site_visit_at, first_contact_at, last_contact_at, last_reply_at, read_at, lost_reason, sample) \
             VALUES ($1, $2, $3, $4, $5, $6::float8::numeric, $7, $8, $9, $10::float8::numeric, $11, 'Hindi', $12, $12, $13, $14, $15, $16, $16, $17, $18, $19, TRUE)",
        )
        .bind(id).bind(name).bind(format!("+91000000{:04}", i + 1)).bind(city).bind(wish).bind(budget * 1e5).bind(source).bind(campaign.map(|c| campaigns[c])).bind(stage)
        .bind((*deal > 0.0).then_some(deal * 1e5)).bind(["Priya", "Karthik"][i % 2]).bind(at).bind(follow)
        .bind(match *stage { "quoted" => Some("Ask about the quotation"), "contacted" => Some("Asked to be called again"), "qualified" => Some("Send the first estimate"), _ => None })
        .bind(visit).bind(touched).bind(replied.then(|| at + Duration::hours(2))).bind((i % 3 != 1).then_some(now)).bind(match *outcome { "not_interested" => Some("Not interested"), "wrong_number" => Some("Wrong number"), _ => None })
        .execute(&mut *tx).await?;
        let mut log: Vec<(&str, String, chrono::DateTime<Utc>)> = vec![("enquiry", format!("Enquiry from {}", crate::store::place(source)), at)];
        if !outcome.is_empty() {
            let call = at + Duration::minutes(6);
            let silent = *outcome == "no_answer";
            let (lines, summary) = if silent { (vec![], String::new()) } else { talk(name, wish, city, outcome) };
            let transcript: Vec<Value> = lines.iter().map(|(w, t)| json!({ "who": w, "text": t })).collect();
            let todo = match *outcome { "site_visit" => json!(["Send the address on WhatsApp"]), "interested" => json!(["Send a first estimate"]), _ => json!([]) };
            sqlx::query("INSERT INTO mkt_calls (id, lead_id, status, due_at, started_at, ended_at, hook_key, seconds, transcript, summary, outcome, details, automatic, created_at) VALUES ($1, $2, $3, $4, $4, $5, '', $6, $7, $8, $9, $10, TRUE, $4)")
                .bind(Uuid::new_v4()).bind(id).bind(if silent { "no_answer" } else { "connected" }).bind(call).bind(call + Duration::minutes(2)).bind((!silent).then(|| 45 + dice.next(100) as i32))
                .bind(Value::Array(transcript)).bind((!silent).then_some(&summary)).bind((!silent).then_some(outcome)).bind(json!({ "concerns": [], "to_do": todo }))
                .execute(&mut *tx).await?;
            log.push(("call", if silent { "No answer".into() } else { summary }, call + Duration::minutes(2)));
        }
        if !fresh {
            log.push(("stage", format!("Moved to {}", crate::store::stage_name(stage)), at + Duration::minutes(12)));
            let first = name.split(' ').next().unwrap_or(name);
            let mut chat = vec![(false, format!("Hello {first}, thank you for your enquiry about {wish}. We will call you soon."), at + Duration::minutes(1), "read")];
            if replied {
                chat.push((true, "Thank you. Can you send me some of your work?".into(), at + Duration::hours(2), "received"));
                if i % 3 != 1 {
                    chat.push((false, "Of course. I am sending you three finished homes. When would a visit suit you?".into(), at + Duration::hours(2) + Duration::minutes(9), "delivered"));
                }
            }
            for (incoming, text, when, status) in chat {
                sqlx::query("INSERT INTO mkt_messages (id, lead_id, incoming, text, status, created_at) VALUES ($1, $2, $3, $4, $5, $6)").bind(Uuid::new_v4()).bind(id).bind(incoming).bind(text).bind(status).bind(when.min(now)).execute(&mut *tx).await?;
            }
        }
        for (kind, text, when) in log {
            sqlx::query("INSERT INTO mkt_activities (id, lead_id, kind, text, created_at) VALUES ($1, $2, $3, $4, $5)").bind(Uuid::new_v4()).bind(id).bind(kind).bind(text).bind(when).execute(&mut *tx).await?;
        }
    }
    tx.commit().await
}
