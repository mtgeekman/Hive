// Release builds on Windows open no console window beside Hive's own.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::Manager;

mod bench;
mod bridge;
mod commands;
mod engine;
mod hive;
mod home;
mod links;
mod local;
mod main_guard;
mod page_health;
#[cfg(test)]
mod phase4_rereview;
#[cfg(test)]
mod phase4_review;
mod preview;
mod preview_nav;
mod ready;
mod terminal;

fn main() -> std::process::ExitCode {
    // Bridge mode (7b.38): an Antigravity session's stdio MCP server, relaying to the Hive
    // running; no window, and no claim on the data folder.
    if let Some(code) = bridge::run_if_asked() {
        return code;
    }
    bench::mark_start();
    // Where this start keeps its files (7b.46), before anything reads them or WebView2 starts.
    home::init();
    // One Hive per data folder (item 244): a start on a folder a Hive already runs on hands it
    // its link, or asks it to come forward, and ends here.
    let link = hive_core::links::link_argument(std::env::args());
    let later = match links::claim(link.as_deref()) {
        links::Claim::HandedOver => return std::process::ExitCode::SUCCESS,
        links::Claim::Run(later) => later,
    };
    // The scan begins now, beside WebView2's start, not after it (7b.43).
    let early = hive::scan_early();
    let mut context = tauri::generate_context!();
    home::apply(&mut context);
    bench::open_unfocused(&mut context);
    tauri::Builder::default()
        .plugin(main_guard::plugin(page_health::began))
        .manage(preview::Pages::default())
        .manage(local::Explaining::default())
        .setup(move |app| {
            bench::moment("setup");
            // Below the others before the size: sent after it, the window kept its first size
            // (2026-11-05, the maximized launch bench at 1024 x 728).
            bench::send_below(app.handle());
            bench::shape_window(app.handle());
            bench::mark_tried(app.handle());
            page_health::hear(app.handle());
            links::serve(app.handle(), link, later);
            Ok(hive::start(app.handle(), early)?)
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::Focused(focused) => hive::focused(window.app_handle(), *focused),
            // Closing ends every process Hive runs, so a running turn, a waiting card or a
            // command running in a terminal is not dropped without the user's say: the UI asks,
            // and calls `quit` on a yes; a page that shows no question has the shell ask (7b.53).
            // Either way Hive ends its processes before it exits (item 252), so the CLI writes each
            // session's spend; once closing, the close goes ahead.
            // A page's sign-in pop-up is a window too, and closes by itself (7b.53 review).
            tauri::WindowEvent::CloseRequested { api, .. } if window.label() == preview::MAIN => {
                if hive::closing() {
                    return;
                }
                api.prevent_close();
                match hive::close_asked(window.app_handle()) {
                    Some(asked) => page_health::ask_to_close(window.app_handle(), asked),
                    None => hive::close(window.app_handle()),
                }
            }
            _ => {}
        })
        // Only Hive's own page may call its commands: a preview page (a child webview of this
        // window, showing any page the user or a session opens) never can (review RV1, Phase
        // 7b.5).
        .invoke_handler({
            let handler: fn(tauri::ipc::Invoke) -> bool = tauri::generate_handler![
                commands::overview,
                commands::cli_status,
                commands::counters,
                commands::place,
                commands::set_hidden,
                commands::set_pinned,
                commands::move_pin,
                commands::create_group,
                commands::rename_group,
                commands::delete_group,
                commands::set_group,
                commands::fold_group,
                commands::create_region,
                commands::update_region,
                commands::move_region,
                commands::delete_region,
                commands::tidy,
                commands::open_session,
                commands::earlier,
                commands::latest,
                commands::payload,
                commands::patch,
                commands::facts,
                commands::open_link,
                commands::live_states,
                commands::warm,
                commands::restart_session,
                commands::send,
                commands::codex_models,
                commands::codex_installed,
                commands::agy_choices,
                commands::agy_image,
                commands::agy_load_again,
                commands::agy_remove,
                commands::agy_usage,
                commands::agy_installed,
                commands::answer,
                commands::answer_site,
                commands::answer_agent,
                commands::set_agent_session,
                commands::answer_proposal,
                commands::answer_elicitation,
                commands::set_open_site,
                commands::interrupt,
                commands::cancel_queued,
                commands::send_now,
                commands::set_model,
                commands::set_effort,
                commands::read_context,
                commands::set_remote_control,
                commands::file_edits,
                commands::settings,
                commands::set_timeline_zoom,
                commands::set_rail_open,
                commands::set_rail_recent,
                commands::set_subprojects_hidden,
                commands::set_tasks_finished_shown,
                commands::set_show_thinking,
                commands::set_tool_folds,
                commands::set_show_hive_messages,
                commands::set_compact_banner,
                commands::set_prompt_suggestions,
                commands::set_auto_compact,
                commands::set_chat_font,
                commands::set_chat_ground,
                commands::set_project_folder,
                commands::set_chat_folder,
                commands::set_terminal_key,
                commands::set_composer_height,
                commands::set_preview_width,
                commands::set_right_panel_width,
                commands::set_file_pane_height,
                commands::set_chat_width,
                commands::set_compact_at,
                commands::set_agents_recent,
                commands::set_agents_unasked,
                commands::set_default_shell,
                links::take_links,
                links::read_link,
                links::locate_line,
                links::set_hive_links,
                local::save_local_server,
                local::remove_local_server,
                local::local_key_saved,
                local::test_local_server,
                local::explain_command,
                local::cancel_explain,
                local::set_explain_server,
                links::hive_links_program,
                links::hive_version,
                commands::skill_findings,
                commands::set_usage_goal,
                commands::set_usage_limits,
                commands::past_limit,
                commands::flash_window,
                commands::claude_md_editor,
                commands::project_spend,
                commands::claude_md_read,
                commands::claude_md_save,
                commands::skills_editor,
                commands::skills_list,
                commands::skill_read,
                commands::skill_save,
                commands::agents_editor,
                commands::agents_list,
                commands::agent_read,
                commands::agent_save,
                commands::list_folder,
                commands::read_file,
                commands::spend_since,
                commands::set_spend_limits,
                commands::make_folder,
                commands::rename_entry,
                commands::move_entry,
                commands::delete_entries,
                commands::save_file,
                commands::set_artifacts,
                commands::set_optimize_prompt,
                commands::set_handoff_prompt,
                commands::set_session_defaults,
                commands::set_default_mode,
                commands::set_sub_tabs,
                commands::third_party_notices,
                commands::tool_catalog,
                commands::dismiss_notice,
                commands::set_link_click,
                commands::installed_fonts,
                commands::preview_tabs,
                commands::preview_open_tab,
                commands::preview_switch_tab,
                commands::preview_tab_url,
                commands::set_preview_tab_cap,
                preview::preview_close_tab,
                preview::preview_show,
                preview::preview_place,
                preview::preview_hide,
                preview::preview_viewport_reset,
                preview::preview_go,
                preview::preview_markdown,
                preview::preview_close,
                commands::notes,
                commands::set_notes,
                commands::tasks,
                commands::task_counts,
                commands::change_tasks,
                commands::inbox,
                commands::read_inbox,
                commands::close_inbox,
                commands::locate_time,
                commands::set_task_lists,
                commands::set_features,
                commands::set_repo,
                commands::set_repo_gitlab,
                commands::repo_suggestion,
                commands::set_commands,
                commands::set_folded,
                commands::set_session_pins,
                commands::set_session_hidden,
                commands::search,
                commands::user_messages,
                commands::user_messages_matching,
                commands::claude_models,
                commands::back_to,
                commands::tool_calls,
                commands::tool_call,
                commands::shell_streams,
                commands::open_agent,
                commands::open_skill,
                commands::task_output,
                commands::path_programs,
                commands::windows_build,
                commands::git_status,
                commands::git_diff,
                commands::git_log,
                commands::git_commit_detail,
                commands::git_commit_diff,
                commands::git_branches,
                commands::git_worktrees,
                commands::git_removal,
                commands::git_tags,
                commands::git_act,
                commands::set_mode,
                commands::stop_session,
                commands::whereabouts,
                commands::delete_sessions,
                commands::reveal_in_explorer,
                commands::sent_files,
                commands::sent_picture,
                commands::sent_text,
                commands::reveal_sent,
                commands::set_alias,
                commands::set_parent,
                commands::pick_folder,
                commands::close_shown,
                commands::quit,
                commands::home_info,
                commands::make_portable,
                commands::follow_session,
                commands::focus,
                commands::place_session,
                commands::focus_set,
                commands::place_set_session,
                terminal::terminal_start,
                terminal::terminal_shells,
                terminal::terminal_attach,
                terminal::terminal_write,
                terminal::terminal_run,
                terminal::terminal_resize,
                terminal::terminal_end,
                terminal::terminal_close,
                terminal::terminal_busy,
                terminal::terminals,
                bench::bench_mode,
                bench::bench_config,
                bench::bench_memory,
                bench::bench_pause,
                bench::bench_line,
            ];
            move |invoke: tauri::ipc::Invoke| {
                let label = invoke.message.webview().label().to_owned();
                if !preview::may_invoke(&label) {
                    invoke
                        .resolver
                        .reject(format!("the {label} webview cannot call Hive's commands"));
                    return true;
                }
                handler(invoke)
            }
        })
        .run(context)
        .expect("Tauri failed to start Hive");
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod config {
    /// Tauri's own drop handling keeps a file from reaching the composer on Windows (7b.9, item 53;
    /// a test firing `drop` by hand would pass with it on).
    #[test]
    fn the_window_leaves_file_drops_to_the_page() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["app"]["windows"][0]["dragDropEnabled"], false);
    }

    /// Item 153: a window holding a child webview is no webview window to Tauri, so once a preview
    /// page exists, a command taking one is refused and a lookup of one finds nothing: Add project
    /// failed, and the taskbar's flash and badge went quiet. The shell asks for the `Window`, which
    /// a preview page does not change. Names built up, so this test does not name them itself.
    ///
    /// One exception (7b.39, decided by the user 2026-12-03): a preview page's sign-in pop-up is
    /// made as a webview window, the only form Tauri's `Create` takes to keep `window.opener`.
    /// Only `preview.rs`'s `popup` may name the type, and it looks no window up; no lookup is
    /// allowed anywhere.
    #[test]
    fn the_shell_never_asks_for_a_webview_window() {
        let sources = [
            ("bench.rs", include_str!("bench.rs")),
            ("commands.rs", include_str!("commands.rs")),
            ("engine.rs", include_str!("engine.rs")),
            ("hive.rs", include_str!("hive.rs")),
            ("main_guard.rs", include_str!("main_guard.rs")),
            ("preview.rs", include_str!("preview.rs")),
            ("terminal.rs", include_str!("terminal.rs")),
        ];
        let names = [
            concat!("Webview", "Window"),
            concat!("get_webview", "_window"),
            concat!("webview", "_windows"),
        ];
        // `popup`, from its line to the closing brace that ends it.
        let without_popup = |text: &str| -> (String, String) {
            let Some(start) = text.find("\nfn popup(") else {
                return (text.to_owned(), String::new());
            };
            let end = text[start..]
                .find("\n}\n")
                .map_or(text.len(), |e| start + e + 3);
            (
                format!("{}{}", &text[..start], &text[end..]),
                text[start..end].to_owned(),
            )
        };
        for (file, text) in sources {
            let (rest, popup) = if file == "preview.rs" {
                without_popup(text)
            } else {
                (text.to_owned(), String::new())
            };
            for name in names {
                assert!(!rest.contains(name), "{file} names {name}");
            }
            // The pop-up makes a window and looks none up.
            for name in &names[1..] {
                assert!(!popup.contains(name), "{file}'s popup names {name}");
            }
        }
        assert!(
            include_str!("preview.rs").contains("\nfn popup("),
            "the pop-up the exception names is gone: drop the exception"
        );
        for name in names {
            assert!(
                !include_str!("main.rs").lines().any(|l| l.contains(name)),
                "main.rs names {name}"
            );
        }
    }

    /// 7b.13, item 104: a preview page asking for other arguments than the main window's cannot be
    /// made, so the two say the same; and naming any replaces Tauri's own, so those are named too.
    #[test]
    fn the_window_and_a_preview_page_start_one_browser() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(
            config["app"]["windows"][0]["additionalBrowserArgs"],
            crate::preview::BROWSER_ARGS
        );
        for argument in [
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection",
            "--max-semi-space-size=8",
            "--initial-old-space-size=16",
            "--heap-growing-percent=30",
        ] {
            assert!(
                crate::preview::BROWSER_ARGS.contains(argument),
                "{argument}"
            );
        }
    }
}
