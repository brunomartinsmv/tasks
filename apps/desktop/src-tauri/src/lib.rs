use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{Local, NaiveDate};
use serde::Serialize;
use tasks_core::{
    Area, CheckinHabitInput, ChecklistItem, CompleteTaskResult, CountdownView,
    CreateCountdownInput, CreateHabitInput, CreateProjectInput, CreateTaskInput, EisenhowerMatrix,
    FinishFocusInput, FinishFocusResult, FocusOverview, FocusSessionView, FocusSettings, Habit,
    HabitCheckin, HabitWithStats, LogFocusInput, Priority, Project, ProjectCompletion,
    ScheduleState, Section, SidebarCounts, StartFocusInput, StructureSummary, Task, TaskStore,
    TodayView, TrashBundle, UpdateCountdownInput, UpdateHabitInput, UpdateProjectInput,
    UpdateTaskInput,
};
use tasks_nlp::ParsedInput;
use tauri::{Emitter, State};

struct AppState {
    store: Arc<Mutex<TaskStore>>,
}

fn today_local() -> NaiveDate {
    Local::now().date_naive()
}

fn map_err(err: impl std::fmt::Display) -> String {
    err.to_string()
}

/// Runs blocking SQLite work off the main UI thread with poison recovery.
async fn with_store<T, F>(state: State<'_, AppState>, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&TaskStore) -> Result<T, String> + Send + 'static,
{
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = store.lock().unwrap_or_else(|e| e.into_inner());
        f(&guard)
    })
    .await
    .map_err(map_err)?
}

#[derive(Debug, Clone, Serialize)]
struct BootstrapPayload {
    today: TodayView,
    structure: StructureSummary,
    counts: SidebarCounts,
    db_path: String,
}

#[tauri::command]
async fn get_bootstrap(state: State<'_, AppState>) -> Result<BootstrapPayload, String> {
    with_store(state, |store| {
        let today_date = today_local();
        Ok(BootstrapPayload {
            today: store.get_today(today_date).map_err(map_err)?,
            structure: store.get_structure().map_err(map_err)?,
            counts: store.get_sidebar_counts(today_date).map_err(map_err)?,
            db_path: tasks_core::default_db_path()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
        })
    })
    .await
}

#[tauri::command]
async fn get_today(state: State<'_, AppState>) -> Result<TodayView, String> {
    with_store(state, |store| store.get_today(today_local()).map_err(map_err)).await
}

#[tauri::command]
async fn get_structure(state: State<'_, AppState>) -> Result<StructureSummary, String> {
    with_store(state, |store| store.get_structure().map_err(map_err)).await
}

#[tauri::command]
async fn get_sidebar_counts(state: State<'_, AppState>) -> Result<SidebarCounts, String> {
    with_store(state, |store| {
        store.get_sidebar_counts(today_local()).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn list_tasks_by_view(
    state: State<'_, AppState>,
    view: String,
    id: Option<String>,
    include_completed: Option<bool>,
) -> Result<Vec<Task>, String> {
    with_store(state, move |store| {
        let today = today_local();
        match view.as_str() {
            "inbox" => store.list_inbox().map_err(map_err),
            "upcoming" => store.list_upcoming(today).map_err(map_err),
            "anytime" => store.list_anytime().map_err(map_err),
            "open" => store.list_open_tasks().map_err(map_err),
            "someday" => store.list_someday().map_err(map_err),
            "logbook" => store.list_logbook(100).map_err(map_err),
            "project" => {
                let pid = id.ok_or_else(|| "project_id ausente".to_string())?;
                store
                    .list_by_project(&pid, include_completed.unwrap_or(false))
                    .map_err(map_err)
            }
            "area" => {
                let aid = id.ok_or_else(|| "area_id ausente".to_string())?;
                store.list_by_area(&aid).map_err(map_err)
            }
            "tag" => {
                let tag = id.ok_or_else(|| "tag ausente".to_string())?;
                store.list_by_tag(&tag).map_err(map_err)
            }
            "search" => {
                let q = id.unwrap_or_default();
                store.search_tasks(&q).map_err(map_err)
            }
            other => Err(format!("Visão desconhecida: {other}")),
        }
    })
    .await
}

#[tauri::command]
async fn get_eisenhower(state: State<'_, AppState>) -> Result<EisenhowerMatrix, String> {
    with_store(state, |store| {
        store.get_eisenhower_matrix().map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn list_trash(state: State<'_, AppState>) -> Result<TrashBundle, String> {
    with_store(state, |store| store.list_trash().map_err(map_err)).await
}

#[tauri::command]
async fn parse_quick_input(
    text: String,
    ignored_starts: Option<Vec<usize>>,
    ignored_raws: Option<Vec<String>>,
) -> ParsedInput {
    tasks_nlp::parse_with_ignored_raws(
        &text,
        today_local(),
        &ignored_starts.unwrap_or_default(),
        &ignored_raws.unwrap_or_default(),
    )
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn quick_add_task(
    state: State<'_, AppState>,
    text: String,
    ignored_starts: Option<Vec<usize>>,
    ignored_raws: Option<Vec<String>>,
    create_missing_projects: Option<bool>,
    default_schedule_state: Option<ScheduleState>,
    default_planned_date: Option<NaiveDate>,
    default_project_id: Option<String>,
    default_area_id: Option<String>,
    default_section_id: Option<String>,
    default_priority: Option<Priority>,
) -> Result<Task, String> {
    // Parse NLP BEFORE acquiring the DB mutex so a parser error can never block/poison the store.
    let parsed = tasks_nlp::parse_with_ignored_raws(
        &text,
        today_local(),
        &ignored_starts.unwrap_or_default(),
        &ignored_raws.unwrap_or_default(),
    );
    let create_missing = create_missing_projects.unwrap_or(false);

    with_store(state, move |store| {
        let title = if parsed.clean_title.trim().is_empty() {
            text.trim().to_string()
        } else {
            parsed.clean_title.clone()
        };

        let planned_date = parsed.planned_date.or(default_planned_date);
        let schedule_state = if planned_date.is_some() {
            Some(ScheduleState::Scheduled)
        } else {
            default_schedule_state
        };

        store
            .quick_add_resolved(
                title,
                parsed.priority.or(default_priority).unwrap_or(Priority::P4),
                schedule_state,
                planned_date,
                parsed.time_block,
                parsed.deadline,
                parsed.recurrence,
                parsed.project_path.as_deref(),
                parsed.section_name.as_deref(),
                create_missing,
                default_project_id,
                default_area_id,
                default_section_id,
                parsed.tags,
            )
            .map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn create_task(state: State<'_, AppState>, input: CreateTaskInput) -> Result<Task, String> {
    with_store(state, move |store| store.create_task(input).map_err(map_err)).await
}

#[tauri::command]
async fn update_task(
    state: State<'_, AppState>,
    id: String,
    input: UpdateTaskInput,
) -> Result<Task, String> {
    with_store(state, move |store| {
        store.update_task(&id, input).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn complete_task(
    state: State<'_, AppState>,
    id: String,
) -> Result<CompleteTaskResult, String> {
    with_store(state, move |store| {
        store.complete_task(&id, today_local()).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn reopen_task(state: State<'_, AppState>, id: String) -> Result<Task, String> {
    with_store(state, move |store| store.reopen_task(&id).map_err(map_err)).await
}

#[tauri::command]
async fn soft_delete_task(state: State<'_, AppState>, id: String) -> Result<(), String> {
    with_store(state, move |store| {
        store.soft_delete_task(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn restore_task(state: State<'_, AppState>, id: String) -> Result<Task, String> {
    with_store(state, move |store| {
        store.restore_task(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn purge_task(state: State<'_, AppState>, id: String) -> Result<(), String> {
    with_store(state, move |store| store.purge_task(&id).map_err(map_err)).await
}

#[tauri::command]
async fn empty_trash(state: State<'_, AppState>) -> Result<(), String> {
    with_store(state, |store| store.empty_trash().map_err(map_err)).await
}

#[tauri::command]
async fn add_checklist_item(
    state: State<'_, AppState>,
    task_id: String,
    title: String,
) -> Result<ChecklistItem, String> {
    with_store(state, move |store| {
        store.add_checklist_item(&task_id, &title).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn toggle_checklist_item(
    state: State<'_, AppState>,
    item_id: String,
) -> Result<ChecklistItem, String> {
    with_store(state, move |store| {
        store.toggle_checklist_item(&item_id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn delete_checklist_item(state: State<'_, AppState>, item_id: String) -> Result<(), String> {
    with_store(state, move |store| {
        store.delete_checklist_item(&item_id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn restore_checklist_item(
    state: State<'_, AppState>,
    item_id: String,
) -> Result<ChecklistItem, String> {
    with_store(state, move |store| {
        store.restore_checklist_item(&item_id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn purge_checklist_item(state: State<'_, AppState>, item_id: String) -> Result<(), String> {
    with_store(state, move |store| {
        store.purge_checklist_item(&item_id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn create_area(state: State<'_, AppState>, name: String) -> Result<Area, String> {
    with_store(state, move |store| store.create_area(&name).map_err(map_err)).await
}

#[tauri::command]
async fn rename_area(state: State<'_, AppState>, id: String, name: String) -> Result<Area, String> {
    with_store(state, move |store| {
        store.rename_area(&id, &name).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn soft_delete_area(state: State<'_, AppState>, id: String) -> Result<(), String> {
    with_store(state, move |store| {
        store.soft_delete_area(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn restore_area(state: State<'_, AppState>, id: String) -> Result<Area, String> {
    with_store(state, move |store| {
        store.restore_area(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn purge_area(state: State<'_, AppState>, id: String) -> Result<(), String> {
    with_store(state, move |store| store.purge_area(&id).map_err(map_err)).await
}

#[tauri::command]
async fn create_project(
    state: State<'_, AppState>,
    input: CreateProjectInput,
) -> Result<Project, String> {
    with_store(state, move |store| {
        store.create_project(input).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn update_project(
    state: State<'_, AppState>,
    id: String,
    input: UpdateProjectInput,
) -> Result<Project, String> {
    with_store(state, move |store| {
        store.update_project(&id, input).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn complete_project(
    state: State<'_, AppState>,
    id: String,
    complete_children: bool,
) -> Result<ProjectCompletion, String> {
    with_store(state, move |store| {
        store
            .complete_project_cascade_at(&id, complete_children, today_local())
            .map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn undo_project_completion(
    state: State<'_, AppState>,
    id: String,
    project_ids: Vec<String>,
    task_ids: Vec<String>,
) -> Result<Project, String> {
    with_store(state, move |store| {
        store
            .undo_project_completion(&id, &project_ids, &task_ids)
            .map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn reopen_project(state: State<'_, AppState>, id: String) -> Result<Project, String> {
    with_store(state, move |store| {
        store.reopen_project(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn list_completed_projects(state: State<'_, AppState>) -> Result<Vec<Project>, String> {
    with_store(state, |store| {
        store.list_completed_projects().map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn soft_delete_project(state: State<'_, AppState>, id: String) -> Result<(), String> {
    with_store(state, move |store| {
        store.soft_delete_project(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn restore_project(state: State<'_, AppState>, id: String) -> Result<Project, String> {
    with_store(state, move |store| {
        store.restore_project(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn purge_project(state: State<'_, AppState>, id: String) -> Result<(), String> {
    with_store(state, move |store| store.purge_project(&id).map_err(map_err)).await
}

#[tauri::command]
async fn create_section(
    state: State<'_, AppState>,
    project_id: String,
    name: String,
) -> Result<Section, String> {
    with_store(state, move |store| {
        store.create_section(&project_id, &name).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn rename_section(
    state: State<'_, AppState>,
    id: String,
    name: String,
) -> Result<Section, String> {
    with_store(state, move |store| {
        store.rename_section(&id, &name).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn soft_delete_section(state: State<'_, AppState>, id: String) -> Result<(), String> {
    with_store(state, move |store| {
        store.soft_delete_section(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn restore_section(state: State<'_, AppState>, id: String) -> Result<Section, String> {
    with_store(state, move |store| {
        store.restore_section(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn purge_section(state: State<'_, AppState>, id: String) -> Result<(), String> {
    with_store(state, move |store| store.purge_section(&id).map_err(map_err)).await
}

// Phase 2: Habits
#[tauri::command]
async fn list_habits(
    state: State<'_, AppState>,
    include_archived: Option<bool>,
) -> Result<Vec<HabitWithStats>, String> {
    with_store(state, move |store| {
        store
            .list_habits_with_stats(today_local(), include_archived.unwrap_or(false))
            .map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn create_habit(
    state: State<'_, AppState>,
    input: CreateHabitInput,
) -> Result<Habit, String> {
    with_store(state, move |store| store.create_habit(input).map_err(map_err)).await
}

#[tauri::command]
async fn update_habit(
    state: State<'_, AppState>,
    id: String,
    input: UpdateHabitInput,
) -> Result<Habit, String> {
    with_store(state, move |store| {
        store.update_habit(&id, input).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn checkin_habit(
    state: State<'_, AppState>,
    input: CheckinHabitInput,
) -> Result<HabitCheckin, String> {
    with_store(state, move |store| {
        store.checkin_habit(input, today_local()).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn clear_habit_checkin(
    state: State<'_, AppState>,
    habit_id: String,
    date: Option<NaiveDate>,
) -> Result<(), String> {
    with_store(state, move |store| {
        store
            .clear_habit_checkin(&habit_id, date.unwrap_or_else(today_local))
            .map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn soft_delete_habit(state: State<'_, AppState>, id: String) -> Result<(), String> {
    with_store(state, move |store| {
        store.soft_delete_habit(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn restore_habit(state: State<'_, AppState>, id: String) -> Result<Habit, String> {
    with_store(state, move |store| {
        store.restore_habit(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn purge_habit(state: State<'_, AppState>, id: String) -> Result<(), String> {
    with_store(state, move |store| store.purge_habit(&id).map_err(map_err)).await
}

#[tauri::command]
async fn restore_habit_checkin(
    state: State<'_, AppState>,
    id: String,
) -> Result<HabitCheckin, String> {
    with_store(state, move |store| {
        store.restore_habit_checkin(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn purge_habit_checkin(state: State<'_, AppState>, id: String) -> Result<(), String> {
    with_store(state, move |store| {
        store.purge_habit_checkin(&id).map_err(map_err)
    })
    .await
}

// Phase 2: Focus Sessions (Pomodoro / Stopwatch)
#[tauri::command]
async fn get_focus_overview(state: State<'_, AppState>) -> Result<FocusOverview, String> {
    with_store(state, |store| {
        store.get_focus_overview(today_local()).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn update_focus_settings(
    state: State<'_, AppState>,
    settings: FocusSettings,
) -> Result<FocusSettings, String> {
    with_store(state, move |store| {
        store.update_focus_settings(settings).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn start_focus_session(
    state: State<'_, AppState>,
    input: StartFocusInput,
) -> Result<FocusSessionView, String> {
    with_store(state, move |store| {
        store
            .start_focus_session(input, today_local())
            .map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn pause_focus_session(
    state: State<'_, AppState>,
    id: String,
) -> Result<FocusSessionView, String> {
    with_store(state, move |store| {
        store.pause_focus_session(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn resume_focus_session(
    state: State<'_, AppState>,
    id: String,
) -> Result<FocusSessionView, String> {
    with_store(state, move |store| {
        store.resume_focus_session(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn finish_focus_session(
    state: State<'_, AppState>,
    input: FinishFocusInput,
) -> Result<FinishFocusResult, String> {
    with_store(state, move |store| {
        store
            .finish_focus_session(input, today_local())
            .map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn log_focus_session(
    state: State<'_, AppState>,
    input: LogFocusInput,
) -> Result<FinishFocusResult, String> {
    with_store(state, move |store| {
        store
            .log_focus_session(input, today_local())
            .map_err(map_err)
    })
    .await
}

// Phase 2: Countdowns
#[tauri::command]
async fn list_countdowns(state: State<'_, AppState>) -> Result<Vec<CountdownView>, String> {
    with_store(state, |store| {
        store.list_countdowns(today_local()).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn create_countdown(
    state: State<'_, AppState>,
    input: CreateCountdownInput,
) -> Result<CountdownView, String> {
    with_store(state, move |store| {
        store
            .create_countdown(input, today_local())
            .map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn update_countdown(
    state: State<'_, AppState>,
    id: String,
    input: UpdateCountdownInput,
) -> Result<CountdownView, String> {
    with_store(state, move |store| {
        store
            .update_countdown(&id, input, today_local())
            .map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn soft_delete_countdown(state: State<'_, AppState>, id: String) -> Result<(), String> {
    with_store(state, move |store| {
        store.soft_delete_countdown(&id).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn restore_countdown(
    state: State<'_, AppState>,
    id: String,
) -> Result<CountdownView, String> {
    with_store(state, move |store| {
        store.restore_countdown(&id, today_local()).map_err(map_err)
    })
    .await
}

#[tauri::command]
async fn purge_countdown(state: State<'_, AppState>, id: String) -> Result<(), String> {
    with_store(state, move |store| {
        store.purge_countdown(&id).map_err(map_err)
    })
    .await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let store = match TaskStore::open_default() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Tasks: não foi possível abrir o banco SQLite local: {err}");
            std::process::exit(1);
        }
    };

    if let Err(err) = tauri::Builder::default()
        .manage(AppState {
            store: Arc::new(Mutex::new(store)),
        })
        .setup(|app| {
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let Ok(watch_store) = TaskStore::open_default() else {
                    return;
                };
                let mut last_rev = watch_store.db_revision().unwrap_or((0, 0));
                loop {
                    std::thread::sleep(Duration::from_millis(750));
                    if let Ok(curr_rev) = watch_store.db_revision()
                        && curr_rev != last_rev
                    {
                        last_rev = curr_rev;
                        let _ = handle.emit("tasks://db-changed", curr_rev.1);
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_bootstrap,
            get_today,
            get_structure,
            get_sidebar_counts,
            list_tasks_by_view,
            get_eisenhower,
            list_trash,
            parse_quick_input,
            quick_add_task,
            create_task,
            update_task,
            complete_task,
            reopen_task,
            soft_delete_task,
            restore_task,
            purge_task,
            empty_trash,
            add_checklist_item,
            toggle_checklist_item,
            delete_checklist_item,
            restore_checklist_item,
            purge_checklist_item,
            create_area,
            rename_area,
            soft_delete_area,
            restore_area,
            purge_area,
            create_project,
            update_project,
            complete_project,
            undo_project_completion,
            reopen_project,
            list_completed_projects,
            soft_delete_project,
            restore_project,
            purge_project,
            create_section,
            rename_section,
            soft_delete_section,
            restore_section,
            purge_section,
            list_habits,
            create_habit,
            update_habit,
            checkin_habit,
            clear_habit_checkin,
            soft_delete_habit,
            restore_habit,
            purge_habit,
            restore_habit_checkin,
            purge_habit_checkin,
            get_focus_overview,
            update_focus_settings,
            start_focus_session,
            pause_focus_session,
            resume_focus_session,
            finish_focus_session,
            log_focus_session,
            list_countdowns,
            create_countdown,
            update_countdown,
            soft_delete_countdown,
            restore_countdown,
            purge_countdown,
        ])
        .run(tauri::generate_context!())
    {
        eprintln!("Tasks: erro ao iniciar aplicativo desktop: {err}");
        std::process::exit(1);
    }
}
