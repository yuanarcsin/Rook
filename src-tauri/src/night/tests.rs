use super::*;

fn local(input: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(input, "%Y-%m-%d %H:%M").unwrap()
}

fn window(start: u32, end: u32) -> NightWindow {
    NightWindow {
        enabled: true,
        start: NaiveTime::from_hms_opt(start, 0, 0).unwrap(),
        end: NaiveTime::from_hms_opt(end, 0, 0).unwrap(),
    }
}

#[test]
fn same_day_window_includes_start_and_excludes_end() {
    let window = window(1, 7);
    for (at, night, next) in [
        ("2026-11-25 00:59", false, "2026-11-25 01:00"),
        ("2026-11-25 01:00", true, "2026-11-25 07:00"),
        ("2026-11-25 06:59", true, "2026-11-25 07:00"),
        ("2026-11-25 07:00", false, "2026-11-26 01:00"),
    ] {
        assert_eq!(window.is_night(local(at)), night, "{at}");
        assert_eq!(window.next_boundary(local(at)), Some(local(next)), "{at}");
    }
}

#[test]
fn overnight_window_uses_one_start_across_midnight() {
    let window = window(23, 7);
    for (at, night, next) in [
        ("2026-11-24 22:59", false, "2026-11-24 23:00"),
        ("2026-11-24 23:00", true, "2026-11-25 07:00"),
        ("2026-11-25 00:00", true, "2026-11-25 07:00"),
        ("2026-11-25 06:59", true, "2026-11-25 07:00"),
        ("2026-11-25 07:00", false, "2026-11-25 23:00"),
    ] {
        assert_eq!(window.is_night(local(at)), night, "{at}");
        assert_eq!(window.next_boundary(local(at)), Some(local(next)), "{at}");
        assert_eq!(
            window.active_start(local(at)),
            night.then(|| local("2026-11-24 23:00"))
        );
    }
}

#[test]
fn disabled_and_equal_times_have_no_night_or_boundary() {
    for window in [
        NightWindow {
            enabled: false,
            ..window(23, 7)
        },
        window(7, 7),
    ] {
        for at in [
            local("2026-11-25 00:00"),
            local("2026-11-25 07:00"),
            local("2026-11-25 23:00"),
        ] {
            assert!(!window.is_night(at));
            assert_eq!(window.next_boundary(at), None);
            assert_eq!(window.active_start(at), None);
        }
    }
}
