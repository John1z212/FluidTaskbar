//! What the dock says and understands in English. The language is one for the whole program, so
//! this is a program of its own.

use dock_core::{
    calc::{calc, number_text},
    cities::{ahead_text, called, find as cities, zone},
    claude::tokens_text,
    clock::{Now, date_text, exact_text, time_text, when_text},
    config::Config,
    dates::{date_of, day_number},
    desk::size_text,
    find::{Found, find, settings},
    rates::{change_text, worth_text},
    says,
    speech::{Speech, english, say, speak, told},
    usage::span_text,
    weather::city_path,
    when::{named_day, reminder, reminder_on},
    widgets::{Detail, Place, Widget},
};

const EAST: i64 = 7 * 3600;

/// 13:00 on Friday, the 25th of December 2026.
fn now() -> f64 {
    (day_number(2026, 12, 25) * 86_400 + 6 * 3600) as f64
}

fn a_reminder_is_read_as_it_is_said() {
    let read = |text: &str| {
        let (what, at) = reminder(text, now(), EAST)?;
        let here = at as i64 + EAST;
        let (_, month, day) = date_of(here.div_euclid(86_400));
        let minute = here.rem_euclid(86_400) / 60;
        Some(format!("{what} | {month}/{day} {}:{:02}", minute / 60, minute % 60))
    };
    for (text, is) in [
        ("3pm meeting", "meeting | 12/25 15:00"),
        ("Meeting at 3:30 PM", "Meeting | 12/25 15:30"),
        ("meeting at 3", "meeting | 12/25 15:00"),
        ("standup at 9", "standup | 12/26 9:00"),
        ("8:30pm call mom", "call mom | 12/25 20:30"),
        ("15:00 meeting", "meeting | 12/25 15:00"),
        ("call mom at 8 tonight", "call mom | 12/25 20:00"),
        ("tonight at 8:30 call mom", "call mom | 12/25 20:30"),
        ("this evening at 7 dinner", "dinner | 12/25 19:00"),
        ("at 8 in the evening call mom", "call mom | 12/25 20:00"),
        ("tomorrow 8am call mom", "call mom | 12/26 8:00"),
        ("tomorrow morning at 7 run", "run | 12/26 7:00"),
        ("call Mom tomorrow at 6 pm", "call Mom | 12/26 18:00"),
        ("in 30 min drink water", "drink water | 12/25 13:30"),
        ("drink water in 2 hours", "drink water | 12/25 15:00"),
        ("in an hour check the oven", "check the oven | 12/25 14:00"),
        ("in half an hour tea", "tea | 12/25 13:30"),
        ("tea 5 minutes", "tea | 12/25 13:05"),
        ("tea 10 min from now", "tea | 12/25 13:10"),
        ("30 min run at 6pm", "30 min run | 12/25 18:00"),
        ("on Monday at 9am standup", "standup | 12/28 9:00"),
        ("next friday 5pm party", "party | 1/1 17:00"),
        ("Dec 28 9:00 hand in the report", "hand in the report | 12/28 9:00"),
        ("pay rent January 3rd, 10am", "pay rent | 1/3 10:00"),
        ("3 Jan 2027 at noon lunch", "lunch | 1/3 12:00"),
        ("1/3 10am pay rent", "pay rent | 1/3 10:00"),
        ("28/12 10am pay rent", "pay rent | 12/28 10:00"),
        ("meeting in the office at 4pm", "meeting in the office | 12/25 16:00"),
        ("buy 2 tickets by 6pm", "buy 2 tickets | 12/25 18:00"),
        ("buy 1.5 kg of sugar 6pm", "buy 1.5 kg of sugar | 12/25 18:00"),
        ("evening walk at 6pm", "evening walk | 12/25 18:00"),
        ("may I call at 6pm", "may I call | 12/25 18:00"),
        ("midnight lights off", "lights off | 12/26 0:00"),
    ] {
        assert_eq!(read(text).as_deref(), Some(is), "{text}");
    }
    let wrong = ["meeting", "3pm", "", "25:00 meeting", "13pm meeting", "3:7 meeting", "today at 8am run", "in", "at"];
    for wrong in wrong {
        assert_eq!(read(wrong), None, "{wrong}");
    }
    let monday = day_number(2026, 12, 28);
    let at = reminder_on(monday, "call mom", now(), EAST).map(|(_, at)| at as i64 + EAST);
    assert_eq!(at, Some(monday * 86_400 + 8 * 3600));
}

fn a_day_has_a_name() {
    let day = |text: &str| named_day(text, day_number(2026, 12, 25)).map(|(name, day)| (name, date_of(day)));
    assert_eq!(day("New Year 1/1/2027"), Some(("New Year".into(), (2027, 1, 1))));
    assert_eq!(day("mom's birthday Jan 3"), Some(("mom's birthday".into(), (2027, 1, 3))));
    assert_eq!(day("July 4, 2027 party"), Some(("party".into(), (2027, 7, 4))));
    assert_eq!(day("Halloween 31 October"), Some(("Halloween".into(), (2027, 10, 31))));
    assert_eq!(day("trip 2/6/2027"), Some(("trip".into(), (2027, 2, 6))), "the month first");
    assert_eq!(day("trip 25/6/2027"), Some(("trip".into(), (2027, 6, 25))), "there is no other way");
    for wrong in ["party", "Jan 3", "x Feb 30", "x Jan 45", ""] {
        assert_eq!(day(wrong), None, "{wrong}");
    }
}

fn numbers_and_days_are_written_as_in_english() {
    let sum = |text: &str| calc(text).map(number_text).ok();
    assert_eq!(sum("1,500,000 x 10%").as_deref(), Some("150,000"));
    assert_eq!(sum("1,500 + 0.25").as_deref(), Some("1,500.25"));
    assert_eq!(sum("1.125*2").as_deref(), Some("2.25"), "that is no thousand");
    assert_eq!(calc(&number_text(1_234_567.89)), Ok(1_234_567.89));
    assert_eq!([size_text(1_288_490_189.0), worth_text(26_312.0), worth_text(0.1234)], ["1.2 GB", "26,312", "0.1234"]);
    assert_eq!([change_text(4.0), exact_text(245.3), tokens_text(1_200_000)], ["+4.0%", "4:05.3", "1.2M"]);
    assert_eq!([span_text(12_000.0), ahead_text(-23_400), ahead_text(0)], ["3 h 20 min", "-6 h 30", "Same time"]);
    let at = Now { year: 2026, month: 12, day: 24, weekday: 4, hour: 15, minute: 4, second: 0 };
    assert_eq!((date_text(&at).as_str(), time_text(&at, true, false).as_str()), ("Thu, Dec 24", "3:04 PM"));
    let told = [now() + 5400.0, now() + 86_400.0, now() + 3.0 * 86_400.0].map(|at| when_text(at, now(), EAST));
    assert_eq!(told, ["14:30", "tomorrow 13:00", "Dec 28 13:00"]);
}

fn names_are_found_in_both_languages() {
    for typed in ["hanoi", "Hà Nội", "ha noi"] {
        let name = cities(typed).next().expect("a city");
        assert_eq!((name, called(name)), ("Hà Nội", "Hanoi"));
        assert!(zone(name).is_some(), "it is kept by the name it always had");
    }
    for typed in ["night light", "den dem"] {
        let Found::Setting(at) = &find(typed, &[], settings())[0] else { panic!("{typed}") };
        assert_eq!(told(settings()[*at].names), "Night light");
    }
    assert!(Widget::Bin.fits("recycle") && !Widget::Bin.fits("rac"));
    assert!(city_path("Paris").contains("language=en"));
}

#[test]
fn the_dock_speaks_english() {
    assert!(!english() && Place::Off.name() == "Tắt" && say("một", "one") == "một");
    speak(Speech::English);
    let n = 3;
    assert_eq!((Place::Off.name(), says!("{n} việc", "{n} tasks"), say(1, 2)), ("Off", "3 tasks".into(), 2));
    a_reminder_is_read_as_it_is_said();
    a_day_has_a_name();
    numbers_and_days_are_written_as_in_english();
    names_are_found_in_both_languages();
}

#[test]
fn only_who_is_new_gets_english() {
    let folder = std::env::temp_dir().join(format!("dock-english-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("config.json");
    let new = Config::load(&file);
    assert_eq!((new.speech, new.widgets.shows(Detail::Lunar)), (Speech::English, false));
    new.save(&file).unwrap();
    assert_eq!(Config::load(&file), new);
    // One that was written before there was a choice.
    std::fs::write(&file, r#"{"hover":"drop"}"#).unwrap();
    let old = Config::load(&file);
    assert_eq!((old.speech, old.widgets.shows(Detail::Lunar)), (Speech::Vietnamese, true));
    std::fs::remove_dir_all(&folder).unwrap();
}
