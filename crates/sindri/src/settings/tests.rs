use super::*;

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
fn the_screen_walks_every_schema_field_in_connection_run_and_access_groups() {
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
        "output_headroom",
        "tool_result_headroom",
        "max_turns",
        "timeout",
        "command_budget_ms",
        "output_budget_bytes",
        "extra_writable_paths",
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
            "ssh_agent"
        ],
        "the space flips a key only where the table names it a switch"
    );

    let set = Config {
        thinking: Some(true),
        status: Some(false),
        face: Some(true),
        ssh_agent: Some(false),
        ..Config::default()
    };
    let mut settings = Settings::of(&set);

    for (name, before, after) in [
        ("thinking", "true", "false"),
        ("status", "false", "true"),
        ("face", "true", "false"),
        ("ssh_agent", "false", "true"),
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
    for field in Config::SCHEMA.iter().filter(|field| !field.switch()) {
        at(&mut typed, field.name);
        typed.space();
        assert_eq!(
            shown(&typed, field.name),
            " ",
            "the table calls `{}` no switch, so space is a glyph in its row",
            field.name
        );
    }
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
        ("timeout", "nonsense"),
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
fn a_headroom_row_reads_inactive_until_a_context_window_is_declared() {
    let mut settings = Settings::of(&Config {
        output_headroom: Some(4096),
        tool_result_headroom: Some(2048),
        ..Config::default()
    });
    assert_eq!(
        settings.value(row(&settings, "output_headroom")),
        "4,096 tokens · inactive"
    );
    assert_eq!(
        settings.value(row(&settings, "tool_result_headroom")),
        "2,048 tokens · inactive"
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
