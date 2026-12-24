use std::io::{self, IsTerminal};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use crossterm::event::{self, Event, KeyEventKind};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;

use jot_box::app::{self, AppEvent, AppState, Effect, MutationKind, MutationOutcome, Phase};
use jot_box::config::{self, Config, ConfigError};
use jot_box::feishu::FeishuClient;
use jot_box::setup::{SetupOutcome, SetupState};
use jot_box::terminal::{self, InputEvent, TerminalGuard};
use jot_box::ui;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("--register")) {
        return run_register_cli(&args[1..]);
    }
    run_tui()
}

fn run_register_cli(extra: &[String]) -> ExitCode {
    let force = match extra {
        [] => false,
        [flag] if flag == "--force" => true,
        _ => {
            eprintln!("用法：jot-box --register [--force]");
            return ExitCode::from(2);
        }
    };
    let Some(path) = config::config_path() else {
        eprintln!("jot-box 注册失败：无法确定配置目录");
        return ExitCode::from(1);
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("无法启动异步运行时：{err}");
            return ExitCode::from(1);
        }
    };
    match runtime.block_on(jot_box::register::run(&path, force)) {
        Ok(_) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("jot-box 注册失败：{err}");
            ExitCode::from(1)
        }
    }
}

fn run_tui() -> ExitCode {
    if !io::stdout().is_terminal() {
        eprintln!("jot-box 需要在交互式终端中运行（stdout 不是 TTY）");
        return ExitCode::from(1);
    }
    let _guard = match TerminalGuard::enter() {
        Ok(guard) => guard,
        Err(err) => {
            eprintln!("无法初始化终端：{err}");
            return ExitCode::from(1);
        }
    };
    let no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
    let config = match Config::load() {
        Ok(config) => config,
        Err(ConfigError::Missing { path, .. }) => match run_setup(&path, no_color) {
            Ok(Some(config)) => config,
            Ok(None) => {
                drop(_guard);
                return ExitCode::SUCCESS;
            }
            Err(err) => {
                drop(_guard);
                eprintln!("jot-box 首次配置失败：{err}");
                return ExitCode::from(1);
            }
        },
        Err(err) => {
            drop(_guard);
            eprintln!("jot-box 配置错误：{err}");
            return ExitCode::from(2);
        }
    };
    let _log_guard = init_logging(&config.log_filter);
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            drop(_guard);
            eprintln!("无法启动异步运行时：{err}");
            return ExitCode::from(1);
        }
    };
    let result = runtime.block_on(run_app(config, no_color));
    drop(_guard);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("jot-box 退出：{err}");
            ExitCode::from(1)
        }
    }
}

/// First-run setup wizard: show a TUI form, save the platform config, then reload it.
fn run_setup(path: &Path, no_color: bool) -> io::Result<Option<Config>> {
    let mut state = SetupState::new(config::load_setup_values(path));
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    loop {
        terminal.draw(|frame| ui::render_setup(frame, &state, path, no_color))?;
        let event = event::read()?;
        let Event::Key(key) = event else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        let Some(action) = terminal::translate_setup_key(key) else {
            continue;
        };
        match state.apply(action, path) {
            SetupOutcome::Continue => {}
            SetupOutcome::Quit => return Ok(None),
            SetupOutcome::Saved => {
                let config = Config::load().map_err(io::Error::other)?;
                // run_app creates a fresh ratatui Terminal, which assumes the screen is
                // blank; clear setup leftovers so the first app frame is not drawn over them.
                terminal.clear()?;
                return Ok(Some(config));
            }
        }
    }
}

fn init_logging(filter: &str) -> Option<WorkerGuard> {
    let state_dir = config::log_dir()?;
    std::fs::create_dir_all(&state_dir).ok()?;
    let appender = tracing_appender::rolling::never(&state_dir, "jot-box.log");
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let env_filter = EnvFilter::try_new(filter).unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_writer(writer)
        .with_ansi(false)
        .try_init();
    Some(guard)
}

async fn run_app(config: Config, no_color: bool) -> io::Result<()> {
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    let size = terminal.size()?;
    let mut state = AppState::new((size.width, size.height));
    let (input_tx, mut input_rx) = unbounded_channel::<InputEvent>();
    terminal::spawn_input_thread(input_tx)?;
    let client = Arc::new(FeishuClient::new(config.feishu).map_err(io::Error::other)?);
    let (app_tx, mut app_rx) = unbounded_channel::<AppEvent>();

    state.seq = 1;
    tokio::spawn(run_effect(
        Arc::clone(&client),
        Effect::Bootstrap,
        1,
        app_tx.clone(),
    ));

    let mut input_open = true;
    let mut input_close_pending = false;
    let mut startup_tick: u64 = 0;
    let mut ticker = tokio::time::interval(Duration::from_millis(70));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    ticker.tick().await;
    loop {
        terminal.draw(|frame| ui::render(frame, &state, no_color, startup_tick))?;
        let was_starting = matches!(state.phase, Phase::Starting);
        let event = tokio::select! {
            input = input_rx.recv(), if input_open => match input {
                Some(InputEvent::Key(key)) => match terminal::translate_key(&state, key) {
                    Some(action) => AppEvent::Action(action),
                    None => continue,
                },
                Some(InputEvent::Resize { width, height }) => AppEvent::Resize { width, height },
                Some(InputEvent::Closed) | None => {
                    input_open = false;
                    input_close_pending = true;
                    AppEvent::InputClosed
                }
            },
            app_event = app_rx.recv() => match app_event {
                Some(event) => event,
                None => continue,
            },
            _ = ticker.tick(), if was_starting => {
                startup_tick = startup_tick.saturating_add(1);
                continue;
            }
        };
        let mut effects = app::update(&mut state, event);
        if !was_starting && matches!(state.phase, Phase::Starting) {
            startup_tick = 0;
        }
        if input_close_pending && !state.is_writing() && !state.should_quit {
            input_close_pending = false;
            effects.extend(app::update(&mut state, AppEvent::InputClosed));
        }
        for effect in effects {
            state.seq += 1;
            let seq = state.seq;
            tokio::spawn(run_effect(Arc::clone(&client), effect, seq, app_tx.clone()));
        }
        if state.should_quit {
            break;
        }
    }
    Ok(())
}

async fn run_effect(
    client: Arc<FeishuClient>,
    effect: Effect,
    seq: u64,
    tx: UnboundedSender<AppEvent>,
) {
    match effect {
        Effect::Bootstrap => {
            let result = async {
                client.validate_schema().await?;
                client.list_ideas().await
            }
            .await;
            let _ = tx.send(AppEvent::BootstrapFinished { seq, result });
        }
        Effect::Refresh => {
            let result = client.list_ideas().await;
            let _ = tx.send(AppEvent::RecordsLoaded { seq, result });
        }
        Effect::Create { draft } => {
            let result = async {
                let created_id = client.create_idea(&draft).await?;
                Ok(MutationOutcome {
                    created_id: Some(created_id),
                })
            }
            .await;
            let _ = tx.send(AppEvent::MutationFinished {
                seq,
                kind: MutationKind::Create,
                result,
            });
        }
        Effect::UpdateContent { id, draft } => {
            let result = async {
                client.update_content(&id, &draft).await?;
                Ok(MutationOutcome { created_id: None })
            }
            .await;
            let _ = tx.send(AppEvent::MutationFinished {
                seq,
                kind: MutationKind::Update,
                result,
            });
        }
        Effect::UpdateStatus { id, status } => {
            let result = async {
                client.update_status(&id, status).await?;
                Ok(MutationOutcome { created_id: None })
            }
            .await;
            let _ = tx.send(AppEvent::MutationFinished {
                seq,
                kind: MutationKind::Update,
                result,
            });
        }
        Effect::UpdatePinned { id, pinned } => {
            let result = async {
                client.update_pinned(&id, pinned).await?;
                Ok(MutationOutcome { created_id: None })
            }
            .await;
            let _ = tx.send(AppEvent::MutationFinished {
                seq,
                kind: MutationKind::Update,
                result,
            });
        }
        Effect::Delete { id } => {
            let result = async {
                client.delete_idea(&id).await?;
                Ok(MutationOutcome { created_id: None })
            }
            .await;
            let _ = tx.send(AppEvent::MutationFinished {
                seq,
                kind: MutationKind::Delete,
                result,
            });
        }
    }
}
