use super::*;
use crate::ink::Face;

fn decided() -> Config {
    Config {
        model: Some(String::from("claude-sonnet-4-5")),
        thinking: Some(true),
        api_key: Some(String::from("sk-not-a-real-key")),
        ..Config::default()
    }
}

fn shown(settings: &Settings, key: &str) -> String {
    settings
        .rows()
        .find(|(name, _)| *name == key)
        .map(|(_, text)| text.to_owned())
        .unwrap_or_else(|| panic!("the screen has a row for {key}"))
}

fn at(settings: &mut Settings, key: &str) {
    while settings.walked(Move::Previous) {}
    for _ in 0..settings.rows().count() + 2 {
        if settings
            .rows()
            .nth(settings.current())
            .map(|(name, _)| name)
            == Some(key)
        {
            return;
        }
        settings.walked(Move::Next);
    }
    panic!("{key} is a key of the schema, so the screen has a row for it");
}

#[test]
fn the_screen_walks_live_settings_in_connection_run_and_access_groups() {
    let order = [
        "provider",
        "model",
        "route",
        "base_url",
        "api_key",
        "extra_headers",
        "responses_continuation",
        "responses_store",
        "responses_continuation_verified",
        "native_compaction",
        "native_compaction_verified",
        "thinking",
        "context_window",
        "max_output_tokens",
        "output_headroom",
        "tool_result_headroom",
        "max_turns",
        "timeout",
        "command_budget_ms",
        "output_budget_bytes",
        "extra_writable_paths",
        "network_isolation",
        "ssh_agent",
        "status",
        "face",
    ];

    let settings = Settings::of(&Config::default());
    let rows: Vec<&str> = settings.rows().map(|(key, _)| key).collect();

    assert_eq!(
        rows, order,
        "the screen groups all schema fields by purpose"
    );
}

#[test]
fn a_row_starts_holding_the_value_in_force_whichever_layer_spoke_it() {
    let settings = Settings::of(&decided());

    assert_eq!(shown(&settings, "model"), "claude-sonnet-4-5");
    assert_eq!(
        shown(&settings, "thinking"),
        "true",
        "a switch reads as the word it will be written as"
    );
    assert_eq!(
        shown(&settings, "timeout"),
        "",
        "a key nothing speaks for is a row with nothing in it, because unset is a state"
    );
}

#[test]
fn a_secret_is_a_mask_and_the_first_glyph_replaces_it_rather_than_piling_onto_it() {
    let mut settings = Settings::of(&decided());
    at(&mut settings, "api_key");
    assert_eq!(
        shown(&settings, "api_key"),
        MASK,
        "a frame may not hold a secret, so the row says a key is set and not which"
    );

    settings.key(Key::Char('n'));

    assert_eq!(
        shown(&settings, "api_key"),
        "n",
        "the mask is what the file holds, not what the reader typed, so a glyph \
             replaces it: a mask saved as a key would be a key of bullets"
    );
}

#[test]
fn a_screen_no_frame_opened_holds_no_row_and_no_key_changes_one() {
    let mut settings = Settings::default();

    assert!(!settings.clear());
    assert!(!settings.space());
    assert!(!settings.key(Key::Char('x')));
    assert!(!settings.walked(Move::Next));
    assert!(
        settings.touched().is_empty(),
        "a visit to a screen that was never opened is a file with nothing to write"
    );
}

#[test]
fn ctrl_u_empties_the_value_of_the_row_a_key_acts_on() {
    let mut settings = Settings::of(&decided());
    at(&mut settings, "model");

    assert!(settings.clear());
    assert_eq!(
        shown(&settings, "model"),
        "",
        "an emptied value is a key handed back to the environment, so the row that held \
             the file's model holds nothing"
    );
    assert_eq!(
        settings.touched().rows().collect::<Vec<_>>(),
        vec![("model", "")],
        "and it is the one row the visit will write"
    );
}

#[test]
fn ctrl_u_on_a_row_already_empty_is_not_a_key_that_repaints() {
    let mut settings = Settings::of(&Config::default());
    at(&mut settings, "timeout");

    assert!(!settings.clear());
    assert!(
        settings.touched().is_empty(),
        "there was nothing to empty, so there is nothing to write"
    );
}

#[test]
fn space_flips_a_switch_from_unset_to_on_and_back_off_again() {
    let mut settings = Settings::of(&Config::default());
    at(&mut settings, "ssh_agent");

    settings.space();
    assert_eq!(
        shown(&settings, "ssh_agent"),
        "true",
        "a switch neither on nor off is what a reader pressing it means"
    );
    settings.space();
    assert_eq!(shown(&settings, "ssh_agent"), "false");
    assert_eq!(
        settings.touched().rows().collect::<Vec<_>>(),
        vec![("ssh_agent", "false")]
    );
}

#[test]
fn space_on_a_key_that_is_not_a_switch_is_a_glyph() {
    let mut settings = Settings::of(&Config::default());
    at(&mut settings, "extra_writable_paths");
    settings.key(Key::Char('/'));
    settings.key(Key::Char('a'));

    settings.space();
    settings.key(Key::Char('b'));

    assert_eq!(
        shown(&settings, "extra_writable_paths"),
        format!("/a{}b", ' '),
        "a path may hold a space, and a screen that could not type one could not name a \
             path: only the schema's own switches flip"
    );
}

#[test]
fn space_flips_every_row_the_table_calls_a_switch_and_types_into_every_other() {
    let switches: Vec<&str> = Config::SCHEMA
        .iter()
        .filter(|field| field.switch())
        .map(|field| field.name)
        .collect();
    assert_eq!(
        switches,
        vec![
            "responses_continuation",
            "responses_store",
            "responses_continuation_verified",
            "native_compaction",
            "native_compaction_verified",
            "thinking",
            "status",
            "face",
            "ssh_agent",
            "network_isolation"
        ],
        "the space flips a key only where the table names it a switch"
    );

    let set = Config {
        thinking: Some(true),
        status: Some(false),
        face: Some(true),
        ssh_agent: Some(false),
        network_isolation: Some(false),
        ..Config::default()
    };
    let mut settings = Settings::of(&set);

    for (name, before, after) in [
        ("thinking", "true", "false"),
        ("status", "false", "true"),
        ("face", "true", "false"),
        ("ssh_agent", "false", "true"),
        ("network_isolation", "false", "true"),
    ] {
        at(&mut settings, name);
        assert_eq!(
            shown(&settings, name),
            before,
            "the row of `{name}` holds the word the config does"
        );
        settings.space();
        assert_eq!(
            shown(&settings, name),
            after,
            "the space flips `{name}`, and every other row it left alone still holds its own"
        );
    }

    let mut typed = Settings::of(&Config::default());
    for field in Config::SCHEMA
        .iter()
        .filter(|field| !field.switch() && FIELDS.iter().any(|view| view.key == field.name))
    {
        at(&mut typed, field.name);
        typed.space();
        assert_eq!(
            shown(&typed, field.name),
            if matches!(
                field.kind,
                sindri_core::config::FieldKind::Tokens
                    | sindri_core::config::FieldKind::Integer
                    | sindri_core::config::FieldKind::ByteSize
            ) {
                ""
            } else {
                " "
            },
            "space follows the glyph grammar of `{}`",
            field.name
        );
    }
}

#[test]
fn the_network_isolation_row_says_when_the_boundary_it_sets_bites() {
    let mut settings = Settings::of(&Config::default());
    at(&mut settings, "network_isolation");

    let help = text(&settings.help(72));
    assert!(
        help.contains("Network isolation"),
        "the help is read against the row it belongs to: {help}"
    );
    assert!(
        help.contains("no network"),
        "it says what the setting does to a command: {help}"
    );
    assert!(help.contains("next prompt"), "and when it bites: {help}");
    assert!(
        help.contains("(network_isolation)"),
        "it names the key the way every other help line does: {help}"
    );
}

#[test]
fn a_glyph_lands_in_the_row_the_keys_act_on_and_leaves_every_other_row_alone() {
    let mut settings = Settings::of(&Config::default());
    at(&mut settings, "model");
    settings.key(Key::Char('a'));
    settings.key(Key::Char('b'));
    settings.key(Key::Backspace);
    at(&mut settings, "max_turns");
    settings.key(Key::Char('4'));

    assert_eq!(shown(&settings, "model"), "a");
    assert_eq!(
        settings.touched().rows().collect::<Vec<_>>(),
        vec![("max_turns", "4"), ("model", "a")],
        "the patch is the rows a reader wrote into, in the schema's order"
    );
    assert_eq!(
        shown(&settings, "base_url"),
        "",
        "a row nobody reached is a row with nothing in it"
    );
}

#[test]
fn a_backspace_erases_the_last_glyph_and_takes_a_whole_mask_with_it() {
    let mut settings = Settings::of(&decided());
    at(&mut settings, "model");
    settings.key(Key::Backspace);
    assert_eq!(shown(&settings, "model"), "claude-sonnet-4-");

    at(&mut settings, "api_key");
    settings.key(Key::Backspace);
    assert_eq!(
        shown(&settings, "api_key"),
        "",
        "a secret is not something a screen may hold even between two keystrokes, so a \
             backspace on the mask unsets the row whole rather than nibbling it"
    );
}

#[test]
fn a_refusal_is_said_until_the_reader_writes_something_else() {
    let mut settings = Settings::of(&decided());
    at(&mut settings, "max_turns");
    settings.key(Key::Char('x'));

    settings.refuse("bad value in max_turns: `x` will not parse");
    assert!(
        settings
            .refusal()
            .is_some_and(|reason| reason.contains("max_turns")),
        "a refusal names the key a reader has to go and fix"
    );

    settings.key(Key::Char('1'));
    assert_eq!(
        settings.refusal(),
        None,
        "the reason was about the value that was there, and it has been written over"
    );
}

#[test]
fn wire_selection_uses_supported_words_and_esc_leaves_the_draft_untouched() {
    let mut settings = Settings::of(&Config::default());
    assert!(!settings.activate());
    assert!(!settings.key(Key::Char('x')));
    settings.walked(Move::Next);
    assert!(settings.cancel_editor());
    assert!(settings.touched().is_empty());
    settings.activate();
    settings.walked(Move::Next);
    settings.activate();
    assert_eq!(shown(&settings, "provider"), "openai");
}

#[test]
fn anthropic_has_no_route_editor_and_switching_to_it_clears_an_override() {
    let mut settings = Settings::of(&Config {
        provider: Some(Wire::Openai),
        route: Some(sindri_core::provider::Route::Chat),
        ..Config::default()
    });
    settings.activate();
    settings.walked(Move::Previous);
    settings.activate();
    assert_eq!(shown(&settings, "route"), "");
    at(&mut settings, "route");
    settings.activate();
    assert!(!settings.editing());
}

#[test]
fn automatic_route_is_an_empty_override() {
    let mut settings = Settings::of(&Config {
        provider: Some(Wire::Openai),
        route: Some(sindri_core::provider::Route::Responses),
        ..Config::default()
    });
    at(&mut settings, "route");
    settings.activate();
    settings.walked(Move::Previous);
    settings.walked(Move::Previous);
    settings.activate();
    assert_eq!(shown(&settings, "route"), "");
}

#[test]
fn model_discovery_can_be_replaced_by_manual_entry_and_cancel_restores_the_value() {
    let mut settings = Settings::of(&decided());
    at(&mut settings, "model");
    assert!(settings.activate());
    assert!(settings.clear());
    settings.clear();
    settings.key(Key::Char('x'));
    assert!(settings.cancel_editor());
    assert_eq!(shown(&settings, "model"), "claude-sonnet-4-5");
    assert!(settings.touched().is_empty());
}

#[test]
fn draft_discovery_uses_changed_endpoint_and_preserves_unedited_credentials() {
    let mut settings = Settings::of(&decided());
    at(&mut settings, "base_url");
    settings.activate();
    for glyph in "https://example.test".chars() {
        settings.key(Key::Char(glyph));
    }
    settings.activate();
    let draft = settings.draft(&decided()).unwrap();
    assert_eq!(draft.base_url.as_deref(), Some("https://example.test"));
    assert_eq!(draft.api_key, decided().api_key);
}

#[test]
fn automatic_route_can_be_used_to_discover_models_from_the_draft() {
    let base = Config {
        provider: Some(Wire::Openai),
        route: Some(sindri_core::provider::Route::Chat),
        ..Config::default()
    };
    let mut settings = Settings::of(&base);
    at(&mut settings, "route");
    settings.activate();
    settings.walked(Move::Previous);
    settings.activate();
    assert_eq!(settings.draft(&base).unwrap().route, None);
}

#[test]
fn boolean_choices_have_labels_and_inherited_serialization() {
    let mut settings = Settings::of(&decided());
    at(&mut settings, "thinking");
    settings.activate();
    let text: String = settings
        .body(80)
        .iter()
        .flat_map(|row| row.spans.iter().map(|(text, _)| text.clone()))
        .collect();
    for label in ["On", "Off", "Use inherited value"] {
        assert!(text.contains(label));
    }
    settings.walked(Move::Next);
    settings.activate();
    assert_eq!(shown(&settings, "thinking"), "false");
    settings.activate();
    settings.walked(Move::Next);
    settings.activate();
    assert_eq!(shown(&settings, "thinking"), "");
    settings.space();
    assert_eq!(shown(&settings, "thinking"), "true");
}

#[test]
fn text_confirmation_validates_normalizes_and_escape_restores() {
    for (key, input, expected) in [
        ("timeout", "2m", "120"),
        ("command_budget_ms", "2s", "2000"),
        ("output_budget_bytes", "2KiB", "2048"),
    ] {
        let mut settings = Settings::of(&Config::default());
        at(&mut settings, key);
        settings.activate();
        for c in input.chars() {
            settings.key(Key::Char(c));
        }
        settings.activate();
        assert!(!settings.editing());
        assert_eq!(shown(&settings, key), expected);
    }
    for (key, input) in [
        ("context_window", "0"),
        ("base_url", "not-a-url"),
        ("timeout", "1.5ns"),
    ] {
        let mut settings = Settings::of(&Config::default());
        at(&mut settings, key);
        settings.activate();
        for c in input.chars() {
            settings.key(Key::Char(c));
        }
        settings.activate();
        assert!(settings.editing());
        assert!(settings.refusal().unwrap().contains(key));
        assert_eq!(shown(&settings, key), input);
        settings.cancel_editor();
        assert!(settings.refusal().is_none());
        assert!(settings.touched().is_empty());
        assert_eq!(shown(&settings, key), "");
    }
}

#[test]
fn collections_add_edit_remove_done_and_rollback() {
    let mut settings = Settings::of(&Config::default());
    at(&mut settings, "extra_writable_paths");
    settings.activate();
    settings.activate();
    for c in "/one".chars() {
        settings.key(Key::Char(c));
    }
    settings.activate();
    assert_eq!(shown(&settings, "extra_writable_paths"), "/one");
    settings.activate();
    settings.clear();
    for c in "/two".chars() {
        settings.key(Key::Char(c));
    }
    settings.activate();
    assert_eq!(shown(&settings, "extra_writable_paths"), "/two");
    settings.walked(Move::Next);
    settings.activate();
    assert_eq!(shown(&settings, "extra_writable_paths"), "");
    settings.cancel_editor();
    assert!(settings.touched().is_empty());
    at(&mut settings, "extra_headers");
    settings.activate();
    settings.activate();
    for c in "X-Test".chars() {
        settings.key(Key::Char(c));
    }
    settings.activate();
    for c in "value".chars() {
        settings.key(Key::Char(c));
    }
    settings.activate();
    assert_eq!(shown(&settings, "extra_headers"), "X-Test: value");
    settings.walked(Move::Next);
    settings.walked(Move::Next);
    settings.walked(Move::Next);
    settings.activate();
    assert!(!settings.editing());
    assert_eq!(
        Config::field("extra_headers")
            .unwrap()
            .read(&shown(&settings, "extra_headers"))
            .unwrap()
            .extra_headers
            .unwrap(),
        vec!["X-Test: value"]
    );
}

#[test]
fn credential_replace_is_explicit_and_can_be_restored_or_removed() {
    let mut settings = Settings::of(&decided());
    at(&mut settings, "api_key");
    settings.activate();
    assert!(!settings.key(Key::Char('x')));
    settings.activate();
    settings.key(Key::Char('x'));
    settings.cancel_editor();
    assert_eq!(shown(&settings, "api_key"), MASK);
    assert!(settings.touched().is_empty());
    settings.activate();
    settings.walked(Move::Next);
    settings.activate();
    assert_eq!(shown(&settings, "api_key"), "");
}

#[test]
fn header_refusal_retains_value_and_escape_restores_the_original_list() {
    let mut settings = Settings::of(&Config::default());
    at(&mut settings, "extra_headers");
    settings.activate();
    settings.activate();
    for c in "Bad,Name".chars() {
        settings.key(Key::Char(c));
    }
    settings.activate();
    settings.key(Key::Char('v'));
    settings.activate();
    assert!(settings.refusal().is_some());
    assert!(
        matches!(&settings.editor, Some(Editor::Collection { input: Some((_, value, Some(name))), .. }) if value == "v" && name == "Bad,Name")
    );
    settings.cancel_editor();
    assert!(settings.refusal().is_none());
    assert!(settings.touched().is_empty());
}

#[test]
fn credential_confirmation_keeps_the_secret_not_its_display_mask() {
    let mut settings = Settings::of(&decided());
    at(&mut settings, "api_key");
    settings.activate();
    settings.activate();
    for glyph in "replacement".chars() {
        settings.key(Key::Char(glyph));
    }
    settings.activate();
    assert_eq!(shown(&settings, "api_key"), "replacement");
    assert!(settings.body(80).iter().all(|row| {
        row.spans
            .iter()
            .all(|(text, _)| !text.contains("replacement"))
    }));
}

#[test]
fn context_settings_distinguish_unknown_copilot_support_from_chat_rejection() {
    let mut settings = Settings::of(&Config {
        provider: Some(Wire::Copilot),
        model: Some("served-model".into()),
        route: Some(sindri_core::provider::Route::Responses),
        ..Config::default()
    });
    at(&mut settings, "responses_continuation");
    let status = settings.context_status().unwrap();
    assert!(status.contains("Unknown"));
    assert!(status.contains("Full replay"));
    at(&mut settings, "route");
    settings.replace("chat".into());
    at(&mut settings, "responses_continuation");
    assert!(settings.context_status().unwrap().contains("Unsupported"));
}

#[test]
fn context_diagnostics_follow_unsaved_flags_and_explain_refusal() {
    let base = Config {
        provider: Some(Wire::Openai),
        model: Some("served-model".into()),
        route: Some(sindri_core::provider::Route::Responses),
        ..Config::default()
    };
    let mut settings = Settings::of(&base);
    at(&mut settings, "responses_continuation");
    settings.replace("true".into());
    assert!(
        settings
            .context_status()
            .unwrap()
            .contains("responses_store=true")
    );
    at(&mut settings, "responses_store");
    settings.replace("true".into());
    assert!(
        settings
            .context_status()
            .unwrap()
            .contains("Response chaining")
    );
    let draft = settings.draft(&base).unwrap();
    assert_eq!(draft.responses_store, Some(true));
    assert_eq!(draft.responses_continuation, Some(true));
}

#[test]
fn navigation_keeps_the_frame_actions_and_list_viewport_stable() {
    for (width, height) in [(68, 38), (68, 22), (36, 23), (36, 13), (36, 7)] {
        let mut settings = Settings::of(&decided());
        let mut positions = None;
        for _ in 0..settings.rows.len() + 2 {
            let rows = settings.frame(width, height);
            let actions: Vec<_> = rows
                .iter()
                .enumerate()
                .filter(|(_, row)| row.choice.is_some_and(|at| at >= settings.rows.len()))
                .map(|(index, _)| index)
                .collect();
            assert_eq!(
                rows.len(),
                usize::from(height).min(settings.body(width).len())
            );
            assert_eq!(actions.len(), 2);
            if let Some(expected) = &positions {
                assert_eq!(
                    &actions,
                    expected,
                    "width {width}, selection {}",
                    settings.current()
                );
            } else {
                positions = Some(actions);
            }
            settings.walked(Move::Next);
        }
    }
}

#[test]
fn full_help_scrolls_without_changing_selection_or_editing_values() {
    let mut settings = Settings::of(&decided());
    at(&mut settings, "responses_continuation");
    let selected = settings.current();
    let before = settings.touched();
    let help = settings.help(36);
    assert!(settings.help_key(Key::Char('?')));
    let rows = settings.frame(36, 3);
    for (row, expected) in rows.iter().zip(&help).take(2) {
        assert_eq!(row.spans, expected.spans);
    }
    assert!(settings.help_key(Key::Down));
    let rows = settings.frame(36, 3);
    assert_eq!(rows[0].spans, help[1].spans);
    assert!(settings.help_key(Key::Enter));
    assert!(!settings.editing());
    assert!(settings.help_key(Key::Escape));
    assert!(!settings.help_open);
    assert_eq!(settings.current(), selected);
    assert_eq!(settings.touched(), before);
}

#[test]
fn help_shortens_consistently_on_short_terminals_and_preserves_text_entry() {
    let mut settings = Settings::of(&decided());
    for (height, help_rows) in [(22, 3), (10, 2), (9, 1), (7, 0)] {
        let footer = settings.footer_with_help(36, help_rows);
        let rows = settings.frame(36, height);
        for (row, expected) in rows[rows.len() - footer.len()..].iter().zip(&footer) {
            assert_eq!(row.spans, expected.spans);
        }
    }
    at(&mut settings, "model");
    settings.activate();
    assert!(!settings.help_key(Key::Char('?')));
}

fn row<'a>(settings: &'a Settings, key: &str) -> &'a Row {
    settings
        .rows
        .iter()
        .find(|row| row.key.name == key)
        .unwrap_or_else(|| panic!("the screen has a row for {key}"))
}

fn text(rows: &[ScreenRow]) -> String {
    rows.iter()
        .flat_map(|row| row.spans.iter().map(|(words, _)| words.as_str()))
        .collect::<Vec<_>>()
        .join("")
}

#[test]
fn headroom_rows_are_active_with_an_assumed_or_named_window() {
    let mut settings = Settings::of(&Config {
        output_headroom: Some(4096),
        tool_result_headroom: Some(2048),
        ..Config::default()
    });
    assert_eq!(
        settings.value(row(&settings, "output_headroom")),
        "4,096 tokens"
    );
    assert_eq!(
        settings.value(row(&settings, "tool_result_headroom")),
        "2,048 tokens"
    );
    assert_eq!(
        settings.value(row(&settings, "max_turns")),
        "Not set",
        "only the headroom rows depend on the window"
    );
    at(&mut settings, "context_window");
    settings.replace("200000".into());
    assert_eq!(
        settings.value(row(&settings, "output_headroom")),
        "4,096 tokens"
    );
    assert_eq!(
        settings.value(row(&settings, "tool_result_headroom")),
        "2,048 tokens"
    );
}

#[test]
fn replacing_the_model_drops_the_verified_assertions_and_marks_them_pending() {
    let base = Config {
        provider: Some(Wire::Openai),
        model: Some("served-model".into()),
        route: Some(sindri_core::provider::Route::Responses),
        responses_continuation_verified: Some(true),
        native_compaction_verified: Some(true),
        ..Config::default()
    };
    let mut settings = Settings::of(&base);
    at(&mut settings, "model");
    settings.replace("other-model".into());

    let touched = settings.touched();
    let pending: Vec<_> = touched.rows().collect();
    assert_eq!(
        pending,
        vec![
            ("model", "other-model"),
            ("native_compaction_verified", ""),
            ("responses_continuation_verified", ""),
        ],
        "an assertion about one model does not survive into the next"
    );
    assert!(settings.changed() > 0);
}

#[test]
fn a_row_the_environment_overrules_names_the_variable_in_force() {
    let mut settings = Settings::of(&Config::default());
    settings.told(&[("model", "SINDRI_MODEL")]);
    at(&mut settings, "model");
    assert!(
        text(&settings.help(72)).contains("In force from SINDRI_MODEL; this file is overruled.")
    );
    at(&mut settings, "max_turns");
    assert!(!text(&settings.help(72)).contains("In force from"));
}

#[test]
fn the_footer_says_status_and_face_apply_now_only_once_one_is_pending() {
    let mut settings = Settings::of(&Config::default());
    at(&mut settings, "max_turns");
    settings.replace("40".into());
    assert!(!text(&settings.footer(200)).contains("apply now"));

    at(&mut settings, "status");
    settings.replace("true".into());
    assert!(
        text(&settings.footer(200))
            .contains("Status and appearance apply now; other changes wait for the next run")
    );

    at(&mut settings, "status");
    settings.replace(String::new());
    assert!(!text(&settings.footer(200)).contains("apply now"));

    at(&mut settings, "face");
    settings.replace("false".into());
    assert!(
        text(&settings.footer(200))
            .contains("Status and appearance apply now; other changes wait for the next run")
    );
}

fn drawn_at(rows: &[ScreenRow], at: usize) -> Vec<&ScreenRow> {
    rows.iter().filter(|row| row.choice == Some(at)).collect()
}

fn words(row: &ScreenRow) -> String {
    text(std::slice::from_ref(row))
}

fn at_action(settings: &mut Settings, offset: usize) {
    while settings.walked(Move::Previous) {}
    for _ in 0..settings.rows().count() + offset {
        settings.walked(Move::Next);
    }
}

fn inks(row: &ScreenRow) -> Vec<Ink> {
    row.spans.iter().map(|(_, look)| look.ink()).collect()
}

fn look_of<'a>(row: &'a ScreenRow, words: &str) -> &'a Look {
    row.spans
        .iter()
        .find(|(text, _)| text == words)
        .map(|(_, look)| look)
        .unwrap_or_else(|| panic!("the row draws {words:?} as a span, not {:?}", row.spans))
}

fn blank_marker() -> String {
    pen::blank(pen::cells(list::MARK))
}

#[test]
fn a_selected_field_marks_its_name_in_the_accent_and_leaves_its_value_in_plain_ink() {
    let mut settings = Settings::of(&decided());
    at(&mut settings, "model");
    let current = settings.current();
    let rows = settings.body(80);
    let drawn = drawn_at(&rows, current);
    assert_eq!(
        drawn.len(),
        1,
        "a wide screen sets a field's name and value on one row"
    );
    let selected = drawn[0];
    let value = settings.value(row(&settings, FIELDS[current].key));

    assert_eq!(
        look_of(selected, list::MARK),
        &Look::plain(Ink::Accent),
        "the marker stands in the gutter in the accent"
    );
    assert_eq!(
        look_of(selected, &pen::pad(FIELDS[current].label, 23)),
        &Look::plain(Ink::Accent),
        "the name of a selected field is the accent"
    );

    let beside = drawn_at(&rows, current + 1);
    let beside_value = settings.value(row(&settings, FIELDS[current + 1].key));
    assert_eq!(
        look_of(selected, &value).ink(),
        look_of(beside[0], &beside_value).ink(),
        "a selected field's value keeps the ink an unselected field's value is drawn in"
    );
}

#[test]
fn a_narrow_selected_field_stacks_the_marked_name_over_its_value_in_the_plain_ink() {
    let mut settings = Settings::of(&decided());
    at(&mut settings, "model");
    settings.replace(String::from("a-typed-name"));
    let current = settings.current();
    let drawn: Vec<String> = settings
        .body(40)
        .iter()
        .filter(|row| row.choice == Some(current))
        .map(words)
        .collect();
    let value = settings.value(row(&settings, FIELDS[current].key));

    assert_eq!(
        drawn,
        vec![
            format!("{}{} *", list::MARK, FIELDS[current].label),
            format!("{}{value}", blank_marker()),
        ],
        "the stacked name carries the marker, and the value keeps the marker's cells blank"
    );
    let rows = settings.body(40);
    let stacked = drawn_at(&rows, current);
    assert_eq!(
        inks(stacked[0]),
        vec![Ink::Accent, Ink::Plain],
        "the name is the accent and the mark of a change to its value is not"
    );
    assert_eq!(inks(stacked[1]), vec![Ink::Plain]);
}

#[test]
fn an_action_row_is_the_marker_and_its_words_in_one_ink_and_keeps_no_plate() {
    let mut settings = Settings::of(&decided());
    let actions = settings.rows().count();
    at_action(&mut settings, 0);
    assert_eq!(settings.current(), actions, "Apply follows the last field");

    let rows = settings.body(80);
    let apply = drawn_at(&rows, actions);
    assert_eq!(apply.len(), 1, "an action is one row");
    assert_eq!(
        words(apply[0]),
        format!(
            "{}Apply 0 changes · changes affect the next run",
            list::MARK
        ),
        "a selected Apply wears the marker"
    );
    assert_eq!(
        inks(apply[0]),
        vec![Ink::Dim],
        "Apply spends no accent while there is nothing to apply"
    );

    settings.walked(Move::Next);
    let rows = settings.body(80);
    let cancel = drawn_at(&rows, actions + 1);
    assert_eq!(
        words(cancel[0]),
        format!("{}Cancel · discard changes", list::MARK),
        "a selected Cancel wears the marker"
    );
    assert_eq!(
        inks(cancel[0]),
        vec![Ink::Accent],
        "an action carries the accent whole, because the name is the row"
    );
    assert_eq!(
        words(drawn_at(&rows, actions)[0]),
        format!(
            "{}Apply 0 changes · changes affect the next run",
            blank_marker()
        ),
        "an action the walk has left keeps the marker's cells blank"
    );
}

fn assert_no_plate(rows: &[ScreenRow], width: u16) {
    for row in rows {
        for (text, look) in &row.spans {
            assert!(
                !look.faces().has(Face::Reversed),
                "{text:?} wears a reversed plate at width {width}"
            );
            assert_ne!(
                look.ink(),
                Ink::Mark,
                "{text:?} is drawn in the ink that reverses the cell at width {width}"
            );
        }
    }
}

#[test]
fn no_row_of_the_settings_screen_is_drawn_reversed_at_any_width_or_selection() {
    let mut settings = Settings::of(&decided());
    let actions = settings.rows().count();
    while settings.walked(Move::Previous) {}
    for _ in 0..actions + 2 {
        let chosen = settings.current();
        for width in [80u16, 40] {
            let rows = settings.body(width);
            assert_no_plate(&rows, width);
            for row in &rows {
                if words(row).starts_with(list::MARK) {
                    assert_eq!(
                        row.choice,
                        Some(chosen),
                        "{:?} stands marked off the row the walk is on at width {width}",
                        words(row)
                    );
                }
            }
            assert!(
                drawn_at(&rows, chosen)
                    .iter()
                    .any(|row| words(row).starts_with(list::MARK)),
                "the row the walk is on is read by a glyph and not by colour alone at width \
                 {width}"
            );
        }
        settings.walked(Move::Next);
    }
}

#[test]
fn every_editor_the_settings_screen_opens_is_drawn_with_no_reversed_plate() {
    let mut settings = Settings::of(&decided());
    for key in [
        "provider",
        "model",
        "max_turns",
        "extra_writable_paths",
        "api_key",
    ] {
        at(&mut settings, key);
        settings.activate();
        for width in [80u16, 40] {
            assert_no_plate(&settings.body(width), width);
            assert_no_plate(&settings.frame(width, 24), width);
        }
        settings.cancel_editor();
    }
    settings.key(Key::Char('?'));
    assert_no_plate(&settings.frame(80, 24), 80);
}

#[test]
fn limit_help_explains_persistent_shell_interruption_and_background_charging() {
    let mut settings = Settings::of(&Config::default());
    for (key, required) in [
        (
            "timeout",
            vec![
                "foreground",
                "Ctrl-C cancels the run and interrupts foreground work",
                "earlier background work survive",
                "shell loss is explicit",
            ],
        ),
        (
            "command_budget_ms",
            vec![
                "live background descendants",
                "between calls and prompts",
                "idle Bash is free",
                "Spending carries across prompts",
            ],
        ),
        (
            "output_budget_bytes",
            vec![
                "background output between calls and prompts",
                "count once",
                "not a later call's result",
            ],
        ),
    ] {
        at(&mut settings, key);
        let help = text(&settings.help(500));
        for words in required {
            assert!(help.contains(words), "{key}: {help}");
        }
    }
}
