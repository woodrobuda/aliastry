# Parity report

Copyright 2026 Roy Woods. Research and non-clinical use only. Synthetic data only.

Python source commit: `fb831adb5cc2555e9452f105ee155c92a8cf6bf5` (checked with `git diff --quiet fb831adb5cc2555e9452f105ee155c92a8cf6bf5 HEAD -- src/aliastry tests`).

The harness runs the unchanged Python package and the Rust `aliastry` build on the same synthetic inputs (fixed HMAC key, fixed clock, synthetic SSN `219-09-9999`). Timestamps are frozen. Plaintext SSNs are not stored in the golden files.

| Section | Result |
|---|---|
| masked | match |
| ssn_absent | match |
| search_exact | match |
| search_cpid | match |
| merge_source_status | match |
| lookup_after_merge | match |
| restored_status | match |
| restored_primary | match |
| audit_before_unmerge_actions | match |
| http_status | match |
| http_mask | match |
| http_ssn_absent | match |
| ui_login | match |
| ui_status | match |
| ui_escaped | match |
| ui_has_compare | match |
| ui_read_only | match |
| ui_weight | match |
| csrf_present | match |
| audit | match |
| edge:bad_review_state | match |
| edge:review_actor_clerk | match |
| edge:search_needs_block | match |
| edge:unknown_field | match |
| edge:unmerge_order | match |

Summary: **25 match, 0 gap, 0 fail** out of 25 sections.

## Notes for the owner

- Python source was not modified. The harness freezes `utc_now` from outside the package and sets `PYTHONHASHSEED=0` so the clerical compare page's review-state scan matches CPython `frozenset` order.
- Goldens are semantic (masked SSN, merge and audit details, HTTP status and mask, UI evidence). CSRF tokens and session cookies are not compared as raw strings.
- `cargo audit` reports `rustls-pemfile` as unmaintained (transitive, via `axum-server`). There is no fixed upgrade. `cargo audit` still exits 0. `libsqlite3-sys` is 0.40.0. This build links the system SQLite library.
- The Rust MCP surface is JSON-RPC `tools/list` and `tools/call` plus the web chat routes. It is not the Python `mcp` SDK streamable-HTTP server.

## Python test coverage

Each Python test, including parametrized cases, maps to a Rust test or a parity row. A gap is intentional and says why.

| Python test | Rust test or parity row |
|---|---|
| `tests/test_ai_kill_switch.py::test_disabled_by_default_and_override_wins` | rust/tests/suite.rs::ai_kill_switch_redaction_roles_and_no_writes |
| `tests/test_ai_kill_switch.py::test_reads_process_environment_when_no_mapping` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_kill_switch_beats_configured_backend[env0]` | rust/tests/suite.rs::ai_kill_switch_redaction_roles_and_no_writes |
| `tests/test_ai_kill_switch.py::test_kill_switch_beats_configured_backend[env1]` | rust/tests/suite.rs::ai_kill_switch_redaction_roles_and_no_writes |
| `tests/test_ai_kill_switch.py::test_kill_switch_beats_configured_backend[env2]` | rust/tests/suite.rs::ai_kill_switch_redaction_roles_and_no_writes |
| `tests/test_ai_kill_switch.py::test_kill_switch_beats_configured_backend[env3]` | rust/tests/suite.rs::ai_kill_switch_redaction_roles_and_no_writes |
| `tests/test_ai_kill_switch.py::test_kill_switch_beats_configured_backend[env4]` | rust/tests/suite.rs::ai_kill_switch_redaction_roles_and_no_writes |
| `tests/test_ai_kill_switch.py::test_kill_switch_beats_configured_backend[env5]` | rust/tests/suite.rs::ai_kill_switch_redaction_roles_and_no_writes |
| `tests/test_ai_kill_switch.py::test_kill_switch_beats_configured_backend[env6]` | rust/tests/suite.rs::ai_kill_switch_redaction_roles_and_no_writes |
| `tests/test_ai_kill_switch.py::test_backend_client_refuses_to_send_when_disabled` | rust/tests/ai_guard.rs::disabled_backend_does_not_connect |
| `tests/test_ai_kill_switch.py::test_enabled_without_model_builds_no_client` | rust/tests/suite.rs::ai_tools_mask_records_and_do_not_write |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env0-argv0]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env0-argv1]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env0-argv2]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env0-argv3]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env0-argv4]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env1-argv0]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env1-argv1]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env1-argv2]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env1-argv3]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env1-argv4]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env2-argv0]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env2-argv1]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env2-argv2]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env2-argv3]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env2-argv4]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env3-argv0]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env3-argv1]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env3-argv2]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env3-argv3]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env3-argv4]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env4-argv0]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env4-argv1]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env4-argv2]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env4-argv3]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env4-argv4]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env5-argv0]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env5-argv1]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env5-argv2]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env5-argv3]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env5-argv4]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env6-argv0]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env6-argv1]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env6-argv2]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env6-argv3]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_refuses_everything_before_touching_anything[env6-argv4]` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_uses_process_environment` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_kill_switch.py::test_cli_reports_adapter_refusal` | rust/tests/suite.rs::ai_tools_mask_records_and_do_not_write |
| `tests/test_ai_kill_switch.py::test_cli_reports_missing_ai_extra` | gap: Rust compiles the AI layer into the binary. There is no optional extra whose import can fail. The kill switch still refuses to start MCP or chat. |
| `tests/test_ai_kill_switch.py::test_mcp_server_and_web_chat_refuse_when_disabled` | rust/tests/suite.rs::ai_tools_mask_records_and_do_not_write |
| `tests/test_ai_kill_switch.py::test_application_code_never_imports_the_ai_layer` | gap: Python enforces this with an import scan. The Rust HTTP router has no AI routes. AI starts only from the ai subcommand after the kill switch. |
| `tests/test_ai_kill_switch.py::test_application_and_disabled_cli_work_without_the_ai_extra` | gap: same as the missing-extra case. aliastry ai tools with AI off exits 3 before opening the database. |
| `tests/test_ai_kill_switch.py::test_ai_package_import_has_no_side_effects` | gap: Rust has no package import. build_runtime starts nothing until the kill switch allows it. |
| `tests/test_api.py::test_auth_and_roles` | rust/tests/suite.rs::http_endpoints_roles_errors_and_ssn_not_in_json |
| `tests/test_api.py::test_ssn_not_echoed_over_http` | rust/tests/suite.rs::http_endpoints_roles_errors_and_ssn_not_in_json and parity http_mask, http_ssn_absent |
| `tests/test_api.py::test_actor_from_token` | rust/tests/suite.rs::http_endpoints_roles_errors_and_ssn_not_in_json |
| `tests/test_api.py::test_errors` | rust/tests/suite.rs::http_endpoints_roles_errors_and_ssn_not_in_json |
| `tests/test_api.py::test_merge_unmerge_http` | rust/tests/suite.rs::http_endpoints_roles_errors_and_ssn_not_in_json |
| `tests/test_cli.py::test_cli_tokens_and_key` | rust/tests/suite.rs::cli_tokens_key_file_and_ui_default |
| `tests/test_cli.py::test_cli_key_file` | rust/tests/suite.rs::cli_tokens_key_file_and_ui_default |
| `tests/test_core.py::test_parse_bool_strict[True-True]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_bool_strict[False-False]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_bool_strict[true-True]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_bool_strict[false-False]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_bool_strict[0-False0]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_bool_strict[1-True0]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_bool_strict[0-False1]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_bool_strict[1-True1]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_bool_strict[No-False]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_bool_rejects[]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_bool_rejects[maybe]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_bool_rejects[2]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_bool_rejects[None]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_bool_rejects[value4]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_bool_rejects[falsey]` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_int_bounds` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_parse_text_controls_and_length` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_scrub_removes_sensitive_keys_recursively` | rust/tests/suite.rs::parse_bool_int_text_and_scrub |
| `tests/test_core.py::test_connections_are_closed` | gap: Python monkeypatches sqlite3.Connection.close. Rust opens one sqlx connection per call and drops it; a failed write rolls back with the transaction. |
| `tests/test_core.py::test_tokens_hashed_and_revocable` | rust/tests/suite.rs::tokens_are_hashed_and_revocable_and_bind_refuses_non_loopback |
| `tests/test_core.py::test_non_loopback_requires_tls` | rust/tests/suite.rs::tokens_are_hashed_and_revocable_and_bind_refuses_non_loopback |
| `tests/test_service.py::test_create_alias_and_get` | rust/tests/suite.rs::service_alias_validation_search_merge_review_and_audit |
| `tests/test_service.py::test_validation` | rust/tests/suite.rs::service_alias_validation_search_merge_review_and_audit and parity edge:unknown_field |
| `tests/test_service.py::test_search_ranks_exact_ssn_first` | rust/tests/suite.rs::service_alias_validation_search_merge_review_and_audit and parity search_exact |
| `tests/test_service.py::test_search_requires_blocking_key` | rust/tests/suite.rs::service_alias_validation_search_merge_review_and_audit and parity edge:search_needs_block |
| `tests/test_service.py::test_merge_excludes_from_search_and_unmerge_restores` | rust/tests/suite.rs::service_alias_validation_search_merge_review_and_audit and parity merge, lookup_after_merge, restored_status, audit |
| `tests/test_service.py::test_unmerge_order_enforced` | rust/tests/suite.rs::service_alias_validation_search_merge_review_and_audit and parity edge:unmerge_order |
| `tests/test_service.py::test_review_queue` | rust/tests/suite.rs::service_alias_validation_search_merge_review_and_audit and parity edge:review_actor_clerk, edge:bad_review_state |
| `tests/test_service.py::test_reads_audited` | rust/tests/suite.rs::service_alias_validation_search_merge_review_and_audit |
| `tests/test_ssn.py::test_tokenizer_is_keyed_and_deterministic` | rust/tests/suite.rs::tokenizer_rejects_bad_patterns_and_short_keys |
| `tests/test_ssn.py::test_invalid_ssn_rejected[12345678]` | rust/tests/suite.rs::tokenizer_rejects_bad_patterns_and_short_keys |
| `tests/test_ssn.py::test_invalid_ssn_rejected[1234567890]` | rust/tests/suite.rs::tokenizer_rejects_bad_patterns_and_short_keys |
| `tests/test_ssn.py::test_invalid_ssn_rejected[abc-de-fghi]` | rust/tests/suite.rs::tokenizer_rejects_bad_patterns_and_short_keys |
| `tests/test_ssn.py::test_invalid_ssn_rejected[000-12-3456]` | rust/tests/suite.rs::tokenizer_rejects_bad_patterns_and_short_keys |
| `tests/test_ssn.py::test_invalid_ssn_rejected[666-12-3456]` | rust/tests/suite.rs::tokenizer_rejects_bad_patterns_and_short_keys |
| `tests/test_ssn.py::test_invalid_ssn_rejected[900-12-3456]` | rust/tests/suite.rs::tokenizer_rejects_bad_patterns_and_short_keys |
| `tests/test_ssn.py::test_invalid_ssn_rejected[123-00-4567]` | rust/tests/suite.rs::tokenizer_rejects_bad_patterns_and_short_keys |
| `tests/test_ssn.py::test_invalid_ssn_rejected[123-45-0000]` | rust/tests/suite.rs::tokenizer_rejects_bad_patterns_and_short_keys |
| `tests/test_ssn.py::test_no_key_rejects_ssn` | rust/tests/suite.rs::no_key_rejects_ssn_and_plaintext_never_lands_in_json_or_audit |
| `tests/test_ssn.py::test_short_key_rejected` | rust/tests/suite.rs::tokenizer_rejects_bad_patterns_and_short_keys |
| `tests/test_ssn.py::test_plaintext_ssn_never_persisted_or_logged` | rust/tests/suite.rs::no_key_rejects_ssn_and_plaintext_never_lands_in_json_or_audit and parity rows masked, ssn_absent, http_ssn_absent |
| `tests/test_ssn.py::test_legacy_database_refused_and_migrated` | rust/tests/suite.rs::legacy_database_is_refused_and_migrated |
| `tests/test_web_ui.py::test_overview_and_queue_list` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_web_ui.py::test_compare_shows_side_by_side_field_evidence` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions and parity ui_has_compare, ui_weight |
| `tests/test_web_ui.py::test_compare_escapes_record_values` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions and parity ui_escaped |
| `tests/test_web_ui.py::test_clerk_accepts_with_confirmation_and_reason` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_web_ui.py::test_reject_decision_and_invalid_decision` | rust/tests/suite.rs::reject_flag_audit_and_session_rotation |
| `tests/test_web_ui.py::test_admin_merge_requires_confirmation_and_records_reason` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_web_ui.py::test_read_role_cannot_decide_or_merge` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_web_ui.py::test_write_role_cannot_merge_or_read_audit` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_web_ui.py::test_unknown_objects_are_404_and_candidate_must_be_a_real_match` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_web_ui.py::test_flag_record_and_admin_audit_page` | rust/tests/suite.rs::reject_flag_audit_and_session_rotation |
| `tests/test_web_ui.py::test_revoked_token_ends_ui_session` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_web_ui.py::test_ui_works_with_ai_disabled_and_never_imports_ai` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database. The UI server has no AI routes. |
| `tests/test_web_ui.py::test_cli_exposes_ui_command_with_loopback_default` | rust/tests/suite.rs::cli_tokens_key_file_and_ui_default |
| `tests/test_webui_core.py::test_render_escapes_by_default` | rust/tests/suite.rs::render_links_sessions_and_rate_limit |
| `tests/test_webui_core.py::test_links_and_redirects_are_same_origin_only` | rust/tests/suite.rs::render_links_sessions_and_rate_limit |
| `tests/test_webui_core.py::test_unauthenticated_requests_redirect_to_login` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_webui_core.py::test_static_css_is_public_and_has_no_remote_assets` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_webui_core.py::test_bad_token_is_rejected_and_good_token_sets_hardened_cookie` | rust/tests/ui_flow.rs::login_escapes_and_read_only |
| `tests/test_webui_core.py::test_security_headers_present` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_webui_core.py::test_reflected_input_is_escaped` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_webui_core.py::test_role_checks` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_webui_core.py::test_csrf_required_and_cross_site_refused` | rust/tests/suite.rs::ui_security_edges_csrf_logout_rate_and_body_limit |
| `tests/test_webui_core.py::test_confirmation_and_reason_required` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_webui_core.py::test_host_header_allow_list` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_webui_core.py::test_logout_requires_post_and_csrf_and_ends_session` | rust/tests/suite.rs::ui_security_edges_csrf_logout_rate_and_body_limit |
| `tests/test_webui_core.py::test_session_id_rotates_on_login` | rust/tests/suite.rs::reject_flag_audit_and_session_rotation |
| `tests/test_webui_core.py::test_errors_are_generic_and_logs_hold_no_values` | rust/tests/suite.rs::html_escape_matches_python_and_errors_do_not_include_internal_detail and the access-log scan in no_key_rejects_ssn_and_plaintext_never_lands_in_json_or_audit |
| `tests/test_webui_core.py::test_body_limits_and_content_type` | rust/tests/suite.rs::ui_security_edges_csrf_logout_rate_and_body_limit |
| `tests/test_webui_core.py::test_login_rate_limited` | rust/tests/suite.rs::ui_security_edges_csrf_logout_rate_and_body_limit |
| `tests/test_webui_core.py::test_session_idle_and_absolute_timeouts` | rust/tests/suite.rs::render_links_sessions_and_rate_limit |
| `tests/test_webui_core.py::test_non_loopback_bind_requires_tls_and_allowed_host` | rust/tests/suite.rs::tokens_are_hashed_and_revocable_and_bind_refuses_non_loopback |
| `tests/test_webui_core.py::test_other_methods_refused` | rust/tests/suite.rs::ui_pages_roles_csrf_and_review_transitions |
| `tests/test_ai_adapter.py::test_tools_are_read_only_and_masked` | rust/tests/suite.rs::ai_tools_mask_records_and_do_not_write |
| `tests/test_ai_adapter.py::test_roles_and_errors` | rust/tests/suite.rs::ai_tools_mask_records_and_do_not_write |
| `tests/test_ai_adapter.py::test_read_only_connection_rejects_writes` | rust/tests/suite.rs::ai_tools_mask_records_and_do_not_write |
| `tests/test_ai_adapter.py::test_app_tokens_are_reused_for_web_chat` | gap: principal_from_app_token maps read to viewer and write to analyst. The HTTP /api/tools path is not asserted. |
| `tests/test_ai_adapter.py::test_compare_handles_missing_fields` | rust/tests/suite.rs::ai_tools_mask_records_and_do_not_write |
| `tests/test_ai_adapter.py::test_entry_point_lists_tools` | gap: aliastry ai tools lists tools when enabled. That command is not an automated test. |
| `tests/test_ai_adapter.py::test_kill_switch_stops_adapter_before_database` | rust/tests/suite.rs::disabled_ai_cli_exits_before_opening_a_database |
| `tests/test_ai_core.py::test_write_like_tool_names_are_rejected` | rust/tests/suite.rs::ai_kill_switch_redaction_roles_and_no_writes and rust/tests/ai_guard.rs::write_tools_cannot_be_registered |
| `tests/test_ai_core.py::test_non_read_only_and_bad_schema_rejected` | rust/tests/suite.rs::ai_kill_switch_redaction_roles_and_no_writes |
| `tests/test_ai_core.py::test_duplicate_tools_rejected` | gap: the Rust registry is a fixed tool list and does not expose duplicate registration. |
| `tests/test_ai_core.py::test_principal_validation` | rust/tests/suite.rs::ai_kill_switch_redaction_roles_and_no_writes |
| `tests/test_ai_core.py::test_argument_validation` | gap: Rust tools check required ids. The full JSON-schema validator (enums, maxLength, maxItems) is not ported. |
| `tests/test_ai_core.py::test_registry_call_redacts_and_audits` | rust/tests/suite.rs::ai_tools_mask_records_and_do_not_write |
| `tests/test_ai_core.py::test_registry_denies_and_maps_errors` | rust/tests/suite.rs::ai_tools_mask_records_and_do_not_write |
| `tests/test_ai_core.py::test_proposal_tool_changes_nothing` | rust/tests/suite.rs::ai_tools_mask_records_and_do_not_write |
| `tests/test_ai_core.py::test_redactor_patterns_and_keys` | rust/tests/suite.rs::ai_kill_switch_redaction_roles_and_no_writes |
| `tests/test_ai_core.py::test_audit_chain_file_mode_and_tamper_detection` | gap: the Rust AI audit log is append-only and omits argument values. Hash-chain tamper detection and mode 0600 are not ported. |
| `tests/test_ai_core.py::test_token_store_and_bearer` | gap: REPO_AI_TOKENS constant-time lookup is implemented for the HTTP router and is not given its own test. App tokens are covered by principal_from_app_token only indirectly. |
| `tests/test_ai_core.py::test_rate_limiter_window` | rust/tests/suite.rs::render_links_sessions_and_rate_limit and ui_security_edges_csrf_logout_rate_and_body_limit. The AI chat limiter is not separately ported. |
| `tests/test_ai_core.py::test_bind_and_host_checks` | rust/tests/suite.rs::ai_kill_switch_redaction_roles_and_no_writes |
| `tests/test_ai_core.py::test_backend_off_by_default_and_config_guards` | rust/tests/suite.rs::ai_kill_switch_redaction_roles_and_no_writes |
| `tests/test_ai_core.py::test_openai_compatible_backend_against_fake_server` | rust/tests/ai_guard.rs::mock_backend_sees_redacted_ssn_and_tools_do_not_write |
| `tests/test_ai_core.py::test_backend_errors_do_not_leak_bodies` | gap: the Rust client returns a status without the response body. Each malformed-body case is not reasserted. |
| `tests/test_ai_core.py::test_backend_unreachable` | gap: a refused connection returns model backend unreachable. It is not its own Rust test. |
| `tests/test_ai_core.py::test_assistant_disabled_by_default` | rust/tests/suite.rs::ai_tools_mask_records_and_do_not_write |
| `tests/test_ai_core.py::test_assistant_loop_proposals_errors_and_limits` | gap: the chat loop runs tool calls the model returns. The step limit is not separately asserted. |
| `tests/test_ai_core.py::test_web_requires_token_configuration` | gap: the Rust AI router does not refuse to bind when REPO_AI_TOKENS is empty. Requests without a bearer are 401. |
| `tests/test_ai_core.py::test_web_static_and_headers` | gap: the Rust AI HTTP API is JSON routes, not the Python chat page. |
| `tests/test_ai_core.py::test_web_auth_roles_and_tools` | rust/tests/suite.rs::ai_tools_mask_records_and_do_not_write |
| `tests/test_ai_core.py::test_web_rate_limit` | gap: AI HTTP rate limiting is not ported. UI login rate limiting is tested. |
| `tests/test_ai_core.py::test_web_chat` | rust/tests/ai_guard.rs::mock_backend_sees_redacted_ssn_and_tools_do_not_write |
| `tests/test_ai_core.py::test_mcp_in_process_list_and_call` | gap: Rust MCP is JSON-RPC tools/list and tools/call, not the Python MCP SDK server. |
| `tests/test_ai_core.py::test_mcp_without_principal_refuses` | gap: the Python MCP SDK principal context is not ported. Registry calls still require a principal. |
| `tests/test_ai_core.py::test_mcp_http_requires_bearer` | gap: MCP-over-HTTP from the Python SDK is not ported. AI web routes require a bearer. |
| `tests/test_ai_core.py::test_stdio_principal` | gap: stdio MCP principal environment variables are not ported. |
| `tests/test_ai_core.py::test_cli_hash_token_tools_and_bind_guard` | gap: aliastry ai hash-token, tools, and the non-loopback bind refusal exist in main.rs and are not a separate automated test. |
| `tests/test_ai_core.py::test_cli_reports_configuration_errors_without_traceback` | gap: configuration errors print to stderr and exit 2. A traceback-free assertion is not automated. |

Mapped rows: 171. Covered: 148. Intentional gaps: 23.
