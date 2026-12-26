use engine::Bracket;
use engine::cooldown::{CooldownEvent, CooldownTimeline};
use engine::replay::Readiness;

#[test]
fn cooldown_timeline_handles_zero_charge_guards_resets_and_saturating_edges() {
    // Zero cooldown or zero charges -> always Ready, empty busy windows, no panics.
    let zero_cd = CooldownTimeline::from_uses(0, 1, &[1_000, 2_000]);
    assert_eq!(zero_cd.readiness_at(1_500), Readiness::Ready);
    assert!(zero_cd.is_ready_at(1_500));
    assert!(zero_cd.busy_windows().is_empty());
    assert_eq!(zero_cd.longest_ready_gap(0, 10_000, |a, b| b - a), None);

    let zero_chg = CooldownTimeline::from_uses(30_000, 0, &[1_000]);
    assert_eq!(zero_chg.readiness_at(1_500), Readiness::Ready);
    assert!(zero_chg.is_ready_at(1_500));
    assert!(zero_chg.busy_windows().is_empty());
    assert_eq!(zero_chg.longest_ready_gap(0, 10_000, |a, b| b - a), None);

    // Saturating u32::MAX cooldown edge does not overflow.
    let extreme = CooldownTimeline::from_uses(u32::MAX, 1, &[1_000]);
    assert_eq!(
        extreme.readiness_at(2_000),
        Readiness::Wait(u32::MAX - 2_000)
    );
    assert!(!extreme.is_ready_at(2_000));

    // Serial 2-charge recharge + idle_ms + busy_windows + longest_ready_gap.
    let two_chg = CooldownTimeline::from_uses(10_000, 2, &[1_000, 3_000]);
    assert_eq!(two_chg.readiness_at(2_000), Readiness::Ready);
    assert_eq!(two_chg.readiness_at(4_000), Readiness::Wait(7_000));
    assert_eq!(two_chg.readiness_at(11_000), Readiness::Ready);
    assert_eq!(two_chg.busy_windows(), vec![(3_000, 11_000)]);
    assert_eq!(two_chg.idle_ms(0, 12_000), (4_000, true));
    assert_eq!(two_chg.idle_ms(0, 6_000), (3_000, false));
    assert_eq!(
        two_chg.longest_ready_gap(0, 16_000, |a, b| b.saturating_sub(a)),
        Some((5_000, 16_000))
    );

    // Early use before predicted recharge (evidence of reset/CDR) does not accumulate debt.
    let one_chg_early = CooldownTimeline::from_uses(10_000, 1, &[1_000, 3_000]);
    assert_eq!(one_chg_early.idle_ms(0, 14_000), (2_000, true));

    // Reset spell (e.g. Cold Snap) clears pending recharge and truncates open busy window.
    let with_reset = CooldownTimeline::from_events(
        240_000,
        1,
        vec![CooldownEvent::Use(10_000), CooldownEvent::Reset(30_000)],
    );
    assert_eq!(with_reset.busy_windows(), vec![(10_000, 30_000)]);
    assert!(!with_reset.is_ready_at(25_000));
    assert!(with_reset.is_ready_at(30_000));
    assert!(with_reset.is_ready_with_reaction(40_000, 750));
    assert!(!with_reset.is_ready_with_reaction(30_500, 750));
}

#[test]
fn reaction_window_suppresses_ready_charge_used_before_or_after_hit() {
    // 1. Charge IS ready at the cutoff (29_250 ms) and pressed inside [cutoff, at_ms] (29_500 ms).
    // Deleting the early `if self.events.iter().any(|ev| ev.at_ms() >= cutoff) { return false; }`
    // check would fall through to `self.is_ready_at(29_250) == true` and FAIL this assertion.
    let used_before_hit = CooldownTimeline::from_uses(180_000, 1, &[29_500]);
    assert!(used_before_hit.is_ready_at(29_250));
    assert!(!used_before_hit.is_ready_with_reaction(30_000, 750));

    // 2. Charge IS ready at the cutoff (29_250 ms) and pressed AFTER `at_ms` (30_300 ms,
    // between lethal hit at 30_000 ms and UNIT_DIED at 30_700 ms). No upper bound at `at_ms`.
    let used_after_hit = CooldownTimeline::from_uses(180_000, 1, &[30_300]);
    assert!(used_after_hit.is_ready_at(29_250));
    assert!(!used_after_hit.is_ready_with_reaction(30_000, 750));

    // 3. Exact boundary at `cutoff` (29_250 ms) also suppresses, while 1 ms earlier (29_249 ms)
    // on a 2-charge spell leaves 1 charge ready at cutoff and reports ready.
    let two_chg_at_cutoff = CooldownTimeline::from_uses(180_000, 2, &[29_250]);
    assert!(two_chg_at_cutoff.is_ready_at(29_250));
    assert!(!two_chg_at_cutoff.is_ready_with_reaction(30_000, 750));

    let two_chg_before_cutoff = CooldownTimeline::from_uses(180_000, 2, &[29_249]);
    assert!(two_chg_before_cutoff.is_ready_at(29_250));
    assert!(two_chg_before_cutoff.is_ready_with_reaction(30_000, 750));
}

#[test]
fn death_review_suppresses_defensive_pressed_between_lethal_hit_and_unit_died() {
    let line_ms = |sec: u32, ms: u32, body: &str| {
        format!(
            "12/1/2026 01:{:02}:{:02}.{ms:03}-8  {body}\r\n",
            sec / 60,
            sec % 60
        )
    };
    let build_log = |include_post_hit_turtle: bool| {
        let mut log = line_ms(
            0,
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        );
        log += &line_ms(0, 0, "ARENA_MATCH_START,1505,42,2v2,1");
        // Player-0: MM Hunter (254) with Aspect of the Turtle (186265) available.
        let specs = [(0, 254), (1, 64), (2, 256), (3, 257)];
        for (i, spec) in specs {
            log += &line_ms(
                0,
                0,
                &format!(
                    "COMBATANT_INFO,Player-{i},{},{}{spec},[],(0),[]",
                    i % 2,
                    "0,".repeat(22)
                ),
            );
        }
        // Owner identification cast.
        log += &line_ms(
            1,
            0,
            "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0x548,0,99,\"Test\",1",
        );
        // Sustained pressure at 8.000 s, then lethal hit at 10.000 s, then UNIT_DIED at 10.700 s.
        log += &line_ms(
            8,
            0,
            "SPELL_DAMAGE,Player-1,nil,0,0,Player-0,nil,0,0,123,\"Frostbolt\",16,100,100,-1,16",
        );
        log += &line_ms(
            10,
            0,
            "SPELL_DAMAGE,Player-1,nil,0,0,Player-0,nil,0,0,123,\"Frostbolt\",16,100,100,-1,16",
        );
        if include_post_hit_turtle {
            // Player pressed Aspect of the Turtle 400 ms after the lethal hit, 300 ms before UNIT_DIED.
            log += &line_ms(
                10,
                400,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0x511,0,186265,\"Aspect of the Turtle\",1",
            );
        }
        log += &line_ms(10, 700, "UNIT_DIED,0,nil,0,0,Player-0,nil,0x511,0,0");
        log += &line_ms(15, 0, "ARENA_MATCH_END,1,15,0,0");
        log
    };

    let run = |tag: &str, include_post_hit_turtle: bool| {
        let dir = std::env::temp_dir().join(format!("mc-f1-death-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("WoWCombatLog.txt"),
            build_log(include_post_hit_turtle),
        )
        .unwrap();
        let report = engine::import(&dir, dir.join("coach.sqlite")).unwrap();
        let round = report.matches[0].rounds[0].clone();
        let _ = std::fs::remove_dir_all(&dir);
        round
    };

    // Control: without pressing Turtle, DeathRule::D1 MUST fire for Aspect of the Turtle.
    let without_turtle = run("without", false);
    assert!(
        without_turtle
            .death_findings
            .iter()
            .any(|d| d.spell == "Aspect of the Turtle"),
        "control fixture must trigger Aspect of the Turtle death finding, got: {:?}",
        without_turtle.death_findings
    );

    // Fix verification (F1 + F2): pressing Turtle between lethal hit and UNIT_DIED must NOT flag.
    let with_turtle = run("with", true);
    assert!(
        !with_turtle
            .death_findings
            .iter()
            .any(|d| d.spell == "Aspect of the Turtle"),
        "pressing Aspect of the Turtle between lethal hit and UNIT_DIED must suppress false finding, got: {:?}",
        with_turtle.death_findings
    );
    assert!(
        !engine::round_mistakes(&with_turtle, false)
            .iter()
            .any(|m| m.spell.as_deref() == Some("Aspect of the Turtle")),
        "round_mistakes must not emit a false Aspect of the Turtle mistake"
    );
}

#[test]
fn bracket_wire_strings_round_trip_and_fallback_tolerantly() {
    let cases = [
        (Bracket::Arena2v2, "2v2"),
        (Bracket::Arena3v3, "3v3"),
        (Bracket::Shuffle, "Shuffle"),
        (Bracket::Skirmish, "Skirmish"),
        (Bracket::Blitz, "Blitz"),
        (Bracket::Rbg, "RBG"),
        (Bracket::UnratedBg, "Unrated BG"),
        (Bracket::Other("FutureBracket".into()), "FutureBracket"),
    ];
    for (variant, wire) in cases {
        let json = serde_json::to_string(&variant).unwrap();
        assert_eq!(json, format!("\"{wire}\""));
        let decoded: Bracket = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, variant);
        assert_eq!(decoded.as_str(), wire);
    }

    // Start-line mapping (rated vs unrated 2v2/3v3 -> Skirmish, unknown -> None).
    assert_eq!(
        Bracket::from_start_fields("Rated Solo Shuffle", Some("1")),
        Some(Bracket::Shuffle)
    );
    assert_eq!(
        Bracket::from_start_fields("3v3", Some("1")),
        Some(Bracket::Arena3v3)
    );
    assert_eq!(
        Bracket::from_start_fields("3v3", Some("0")),
        Some(Bracket::Skirmish)
    );
    assert_eq!(Bracket::from_start_fields("UnknownMode", Some("1")), None);
}
