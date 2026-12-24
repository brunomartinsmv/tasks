#![recursion_limit = "512"]

use std::io::{self, BufRead, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};

use chrono::{Local, NaiveDate};
use serde_json::{Value, json};
use tasks_core::{
    CheckinHabitInput, CreateCountdownInput, CreateHabitInput, CreateProjectInput,
    CreateTaskInput, FinishFocusInput, FocusSettings, LogFocusInput, Priority, ScheduleState,
    StartFocusInput, TaskStore, TimeBlock, UpdateCountdownInput, UpdateHabitInput,
    UpdateProjectInput, UpdateTaskInput,
};

const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-03-26", "2024-11-05"];

fn main() {
    let store = match TaskStore::open_default() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("tasks-mcp: failed to open database: {err}");
            std::process::exit(1);
        }
    };

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line_res in stdin.lock().lines() {
        let line = match line_res {
            Ok(l) => l,
            Err(err) => {
                eprintln!("tasks-mcp: stdin read error: {err}");
                break;
            }
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let msg: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("Parse error: {err}") }
                });
                let _ = writeln!(out, "{err_resp}");
                let _ = out.flush();
                continue;
            }
        };

        let resp_opt = match catch_unwind(AssertUnwindSafe(|| handle_message(&store, &msg))) {
            Ok(opt) => opt,
            Err(_) => Some(json!({
                "jsonrpc": "2.0",
                "id": msg.get("id").cloned().unwrap_or(Value::Null),
                "error": { "code": -32603, "message": "Internal server error (recovered panic)" }
            })),
        };

        if let Some(resp) = resp_opt {
            if let Err(err) = writeln!(out, "{resp}") {
                eprintln!("tasks-mcp: stdout write error: {err}");
                break;
            }
            let _ = out.flush();
        }
    }
}

fn is_valid_jsonrpc_id(v: &Value) -> bool {
    v.is_string() || v.is_number() || v.is_null()
}

pub fn handle_message(store: &TaskStore, msg: &Value) -> Option<Value> {
    if !msg.is_object() {
        return Some(json!({
            "jsonrpc": "2.0",
            "id": null,
            "error": { "code": -32600, "message": "Invalid Request: expected JSON object" }
        }));
    }

    let raw_id = msg.get("id");
    if let Some(id_val) = raw_id
        && !is_valid_jsonrpc_id(id_val)
    {
        return Some(json!({
            "jsonrpc": "2.0",
            "id": null,
            "error": { "code": -32600, "message": "Invalid Request: id must be string, number, or null" }
        }));
    }
    let id = raw_id.cloned();

    if msg.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(json!({
            "jsonrpc": "2.0",
            "id": id.unwrap_or(Value::Null),
            "error": { "code": -32600, "message": "Invalid Request: jsonrpc must be \"2.0\"" }
        }));
    }

    let Some(method) = msg
        .get("method")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
    else {
        return Some(json!({
            "jsonrpc": "2.0",
            "id": id.unwrap_or(Value::Null),
            "error": { "code": -32600, "message": "Invalid Request: missing or invalid method" }
        }));
    };

    if let Some(p) = msg.get("params")
        && !(p.is_object() || p.is_array())
    {
        return Some(json!({
            "jsonrpc": "2.0",
            "id": id.unwrap_or(Value::Null),
            "error": { "code": -32600, "message": "Invalid Request: params must be an object or array" }
        }));
    }
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));

    // Valid JSON-RPC 2.0 notifications carry no `id` and must not produce a response.
    let id = id?;

    let result = match method {
        "initialize" => {
            let client_version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2024-11-05");
            let negotiated = if SUPPORTED_PROTOCOL_VERSIONS.contains(&client_version) {
                client_version
            } else {
                SUPPORTED_PROTOCOL_VERSIONS[0]
            };
            Ok(json!({
                "protocolVersion": negotiated,
                "capabilities": {
                    "tools": {},
                    "resources": {}
                },
                "serverInfo": {
                    "name": "tasks-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_definitions() })),
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if !is_known_tool(name) {
                Err((-32602, format!("Unknown tool: {name}")))
            } else {
                Ok(call_tool(store, name, &args))
            }
        }
        "resources/list" => Ok(json!({ "resources": resource_definitions() })),
        "resources/read" => {
            let uri = params
                .get("uri")
                .and_then(Value::as_str)
                .unwrap_or_default();
            read_resource(store, uri)
        }
        _ => Err((-32601, format!("Method not found: {method}"))),
    };

    Some(match result {
        Ok(res) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": res
        }),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message }
        }),
    })
}

fn today_local() -> NaiveDate {
    Local::now().date_naive()
}

fn tool_ok(payload: Value) -> Value {
    let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

fn tool_err(message: impl Into<String>) -> Value {
    json!({
        "content": [{ "type": "text", "text": message.into() }],
        "isError": true
    })
}

fn call_tool(store: &TaskStore, name: &str, args: &Value) -> Value {
    match dispatch_tool(store, name, args) {
        Ok(v) => tool_ok(v),
        Err(msg) => tool_err(msg),
    }
}

fn parse_optional_date(args: &Value, key: &str) -> Result<Option<NaiveDate>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
            .map(Some)
            .map_err(|_| format!("Data inválida em '{key}': esperado YYYY-MM-DD, recebido '{s}'")),
        Some(_) => Err(format!("Campo '{key}' deve ser uma string no formato YYYY-MM-DD")),
    }
}

fn dispatch_tool(store: &TaskStore, name: &str, args: &Value) -> Result<Value, String> {
    // Real local date is ALWAYS the authority for validation (e.g., rejecting future habit check-ins).
    let real_today = today_local();
    let query_date = || -> Result<NaiveDate, String> {
        Ok(parse_optional_date(args, "date")?.unwrap_or(real_today))
    };

    match name {
        "get_today" => {
            let d = query_date()?;
            let view = store.get_today(d).map_err(|e| e.to_string())?;
            let counts = store.get_sidebar_counts(d).map_err(|e| e.to_string())?;
            Ok(json!({ "today": view, "counts": counts }))
        }
        "list_tasks" => {
            let d = query_date()?;
            if let Some(q) = args.get("query").and_then(Value::as_str)
                && !q.trim().is_empty()
            {
                let tasks = store.search_tasks(q).map_err(|e| e.to_string())?;
                return Ok(json!({ "tasks": tasks }));
            }
            if let Some(pid) = args.get("project_id").and_then(Value::as_str) {
                let include_completed = args
                    .get("include_completed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let tasks = store
                    .list_by_project(pid, include_completed)
                    .map_err(|e| e.to_string())?;
                return Ok(json!({ "tasks": tasks }));
            }
            if let Some(aid) = args.get("area_id").and_then(Value::as_str) {
                let tasks = store.list_by_area(aid).map_err(|e| e.to_string())?;
                return Ok(json!({ "tasks": tasks }));
            }
            if let Some(tag) = args.get("tag").and_then(Value::as_str) {
                let tasks = store.list_by_tag(tag).map_err(|e| e.to_string())?;
                return Ok(json!({ "tasks": tasks }));
            }
            let view = args
                .get("view")
                .and_then(Value::as_str)
                .unwrap_or("inbox");
            let tasks = match view {
                "inbox" => store.list_inbox().map_err(|e| e.to_string())?,
                "upcoming" => store.list_upcoming(d).map_err(|e| e.to_string())?,
                "anytime" => store.list_anytime().map_err(|e| e.to_string())?,
                "someday" => store.list_someday().map_err(|e| e.to_string())?,
                "logbook" => store.list_logbook(50).map_err(|e| e.to_string())?,
                "today" => {
                    let t = store.get_today(d).map_err(|e| e.to_string())?;
                    return Ok(json!({ "today": t }));
                }
                "trash" => {
                    let trash = store.list_trash().map_err(|e| e.to_string())?;
                    return Ok(json!({ "trash": trash }));
                }
                other => return Err(format!("Visão desconhecida: {other}")),
            };
            Ok(json!({ "view": view, "tasks": tasks }))
        }
        "quick_add_task" => {
            let input = args
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: text".to_string())?;
            let create_missing = args
                .get("create_missing_projects")
                .and_then(Value::as_bool)
                .unwrap_or(false);

            let parsed = tasks_nlp::parse(input, real_today, &[]);
            let title = if parsed.clean_title.trim().is_empty() {
                input.trim().to_string()
            } else {
                parsed.clean_title.clone()
            };

            let task = store
                .quick_add_resolved(
                    title,
                    parsed.priority.unwrap_or(Priority::P4),
                    None,
                    parsed.planned_date,
                    parsed.time_block,
                    parsed.deadline,
                    parsed.recurrence.clone(),
                    parsed.project_path.as_deref(),
                    parsed.section_name.as_deref(),
                    create_missing,
                    None,
                    None,
                    None,
                    parsed.tags.clone(),
                )
                .map_err(|e| e.to_string())?;

            Ok(json!({ "task": task, "parsed": parsed }))
        }
        "create_task" => {
            let input: CreateTaskInput =
                serde_json::from_value(args.clone()).map_err(|e| format!("Entrada inválida: {e}"))?;
            let task = store.create_task(input).map_err(|e| e.to_string())?;
            Ok(json!({ "task": task }))
        }
        "update_task" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let mut body = args.clone();
            if let Some(obj) = body.as_object_mut() {
                obj.remove("id");
            }
            let input: UpdateTaskInput =
                serde_json::from_value(body).map_err(|e| format!("Entrada inválida: {e}"))?;
            let task = store.update_task(id, input).map_err(|e| e.to_string())?;
            Ok(json!({ "task": task }))
        }
        "complete_task" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let res = store
                .complete_task(id, real_today)
                .map_err(|e| e.to_string())?;
            Ok(json!(res))
        }
        "reopen_task" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let task = store.reopen_task(id).map_err(|e| e.to_string())?;
            Ok(json!({ "task": task }))
        }
        "cancel_task" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let task = store.cancel_task(id).map_err(|e| e.to_string())?;
            Ok(json!({ "task": task }))
        }
        "soft_delete_task" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            store.soft_delete_task(id).map_err(|e| e.to_string())?;
            Ok(json!({ "moved_to_trash": true, "task_id": id }))
        }
        "restore_task" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let task = store.restore_task(id).map_err(|e| e.to_string())?;
            Ok(json!({ "task": task }))
        }
        "manage_checklist" => {
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: action".to_string())?;
            match action {
                "add" => {
                    let task_id = args
                        .get("task_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "task_id obrigatório para action=add".to_string())?;
                    let title = args
                        .get("title")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "title obrigatório para action=add".to_string())?;
                    let item = store
                        .add_checklist_item(task_id, title)
                        .map_err(|e| e.to_string())?;
                    Ok(json!({ "item": item }))
                }
                "toggle" => {
                    let item_id = args
                        .get("item_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "item_id obrigatório para action=toggle".to_string())?;
                    let item = store
                        .toggle_checklist_item(item_id)
                        .map_err(|e| e.to_string())?;
                    Ok(json!({ "item": item }))
                }
                "delete" => {
                    let item_id = args
                        .get("item_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "item_id obrigatório para action=delete".to_string())?;
                    store
                        .delete_checklist_item(item_id)
                        .map_err(|e| e.to_string())?;
                    Ok(json!({ "deleted": true, "item_id": item_id }))
                }
                other => Err(format!("Ação de checklist desconhecida: {other}")),
            }
        }
        "list_structure" => {
            let mut structure = store.get_structure().map_err(|e| e.to_string())?;
            if args.get("include_completed").and_then(Value::as_bool) == Some(true) {
                structure.projects = store.list_projects(true).map_err(|e| e.to_string())?;
            }
            Ok(json!(structure))
        }
        "rename_area" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: name".to_string())?;
            let area = store.rename_area(id, name).map_err(|e| e.to_string())?;
            Ok(json!({ "area": area }))
        }
        "rename_section" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: name".to_string())?;
            let section = store.rename_section(id, name).map_err(|e| e.to_string())?;
            Ok(json!({ "section": section }))
        }
        "reopen_project" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let project = store.reopen_project(id).map_err(|e| e.to_string())?;
            Ok(json!({ "project": project }))
        }
        "create_area" => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: name".to_string())?;
            let area = store.create_area(name).map_err(|e| e.to_string())?;
            Ok(json!({ "area": area }))
        }
        "create_project" => {
            let input: CreateProjectInput =
                serde_json::from_value(args.clone()).map_err(|e| format!("Entrada inválida: {e}"))?;
            let project = store.create_project(input).map_err(|e| e.to_string())?;
            Ok(json!({ "project": project }))
        }
        "update_project" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let mut body = args.clone();
            if let Some(obj) = body.as_object_mut() {
                obj.remove("id");
            }
            let input: UpdateProjectInput =
                serde_json::from_value(body).map_err(|e| format!("Entrada inválida: {e}"))?;
            let project = store.update_project(id, input).map_err(|e| e.to_string())?;
            Ok(json!({ "project": project }))
        }
        "soft_delete_project" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            store.soft_delete_project(id).map_err(|e| e.to_string())?;
            Ok(json!({ "moved_to_trash": true, "project_id": id }))
        }
        "restore_project" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let project = store.restore_project(id).map_err(|e| e.to_string())?;
            Ok(json!({ "project": project }))
        }
        "soft_delete_area" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            store.soft_delete_area(id).map_err(|e| e.to_string())?;
            Ok(json!({ "moved_to_trash": true, "area_id": id }))
        }
        "restore_area" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let area = store.restore_area(id).map_err(|e| e.to_string())?;
            Ok(json!({ "area": area }))
        }
        "create_section" => {
            let project_id = args
                .get("project_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: project_id".to_string())?;
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: name".to_string())?;
            let section = store
                .create_section(project_id, name)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "section": section }))
        }
        "soft_delete_section" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            store.soft_delete_section(id).map_err(|e| e.to_string())?;
            Ok(json!({ "moved_to_trash": true, "section_id": id }))
        }
        "restore_section" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let section = store.restore_section(id).map_err(|e| e.to_string())?;
            Ok(json!({ "section": section }))
        }
        "restore_checklist_item" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let item = store.restore_checklist_item(id).map_err(|e| e.to_string())?;
            Ok(json!({ "item": item }))
        }
        "restore_habit_checkin" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let checkin = store.restore_habit_checkin(id).map_err(|e| e.to_string())?;
            Ok(json!({ "checkin": checkin }))
        }
        "complete_project" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let complete_children = args
                .get("complete_children")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let project = store
                .complete_project_at(id, complete_children, real_today)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "project": project }))
        }
        "get_eisenhower_matrix" => {
            let matrix = store.get_eisenhower_matrix().map_err(|e| e.to_string())?;
            Ok(json!(matrix))
        }
        // Phase 2: Habits
        "list_habits" => {
            let d = query_date()?;
            let include_archived = args
                .get("include_archived")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let habits = store
                .list_habits_with_stats(d, include_archived)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "habits": habits }))
        }
        "create_habit" => {
            let input: CreateHabitInput =
                serde_json::from_value(args.clone()).map_err(|e| format!("Entrada inválida: {e}"))?;
            let habit = store.create_habit(input).map_err(|e| e.to_string())?;
            Ok(json!({ "habit": habit }))
        }
        "update_habit" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let mut body = args.clone();
            if let Some(obj) = body.as_object_mut() {
                obj.remove("id");
            }
            let input: UpdateHabitInput =
                serde_json::from_value(body).map_err(|e| format!("Entrada inválida: {e}"))?;
            let habit = store.update_habit(id, input).map_err(|e| e.to_string())?;
            Ok(json!({ "habit": habit }))
        }
        "checkin_habit" => {
            let _ = parse_optional_date(args, "date")?;
            let input: CheckinHabitInput =
                serde_json::from_value(args.clone()).map_err(|e| format!("Entrada inválida: {e}"))?;
            let checkin = store
                .checkin_habit(input, real_today)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "checkin": checkin }))
        }
        "clear_habit_checkin" => {
            let habit_id = args
                .get("habit_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: habit_id".to_string())?;
            let target_date = parse_optional_date(args, "date")?.unwrap_or(real_today);
            store
                .clear_habit_checkin(habit_id, target_date)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "cleared": true, "habit_id": habit_id, "date": target_date }))
        }
        "soft_delete_habit" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            store.soft_delete_habit(id).map_err(|e| e.to_string())?;
            Ok(json!({ "moved_to_trash": true, "habit_id": id }))
        }
        "restore_habit" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let habit = store.restore_habit(id).map_err(|e| e.to_string())?;
            Ok(json!({ "habit": habit }))
        }
        // Phase 2: Focus Sessions (Pomodoro / Stopwatch)
        "get_focus_overview" => {
            let d = query_date()?;
            let overview = store.get_focus_overview(d).map_err(|e| e.to_string())?;
            Ok(json!(overview))
        }
        "update_focus_settings" => {
            let settings: FocusSettings =
                serde_json::from_value(args.clone()).map_err(|e| format!("Entrada inválida: {e}"))?;
            let saved = store
                .update_focus_settings(settings)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "settings": saved }))
        }
        "start_focus_session" => {
            let input: StartFocusInput =
                serde_json::from_value(args.clone()).map_err(|e| format!("Entrada inválida: {e}"))?;
            let session = store
                .start_focus_session(input, real_today)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "session": session }))
        }
        "pause_focus_session" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let session = store.pause_focus_session(id).map_err(|e| e.to_string())?;
            Ok(json!({ "session": session }))
        }
        "resume_focus_session" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let session = store.resume_focus_session(id).map_err(|e| e.to_string())?;
            Ok(json!({ "session": session }))
        }
        "finish_focus_session" => {
            let input: FinishFocusInput =
                serde_json::from_value(args.clone()).map_err(|e| format!("Entrada inválida: {e}"))?;
            let result = store
                .finish_focus_session(input, real_today)
                .map_err(|e| e.to_string())?;
            Ok(json!(result))
        }
        "log_focus_session" => {
            let input: LogFocusInput =
                serde_json::from_value(args.clone()).map_err(|e| format!("Entrada inválida: {e}"))?;
            let result = store
                .log_focus_session(input, real_today)
                .map_err(|e| e.to_string())?;
            Ok(json!(result))
        }
        // Phase 2: Countdowns
        "list_countdowns" => {
            let d = query_date()?;
            let countdowns = store.list_countdowns(d).map_err(|e| e.to_string())?;
            Ok(json!({ "countdowns": countdowns }))
        }
        "create_countdown" => {
            let input: CreateCountdownInput =
                serde_json::from_value(args.clone()).map_err(|e| format!("Entrada inválida: {e}"))?;
            let countdown = store
                .create_countdown(input, real_today)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "countdown": countdown }))
        }
        "update_countdown" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let mut body = args.clone();
            if let Some(obj) = body.as_object_mut() {
                obj.remove("id");
            }
            let input: UpdateCountdownInput =
                serde_json::from_value(body).map_err(|e| format!("Entrada inválida: {e}"))?;
            let countdown = store
                .update_countdown(id, input, real_today)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "countdown": countdown }))
        }
        "soft_delete_countdown" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            store.soft_delete_countdown(id).map_err(|e| e.to_string())?;
            Ok(json!({ "moved_to_trash": true, "countdown_id": id }))
        }
        "restore_countdown" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Campo obrigatório ausente: id".to_string())?;
            let countdown = store
                .restore_countdown(id, real_today)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "countdown": countdown }))
        }
        other => Err(format!("Ferramenta desconhecida: {other}")),
    }
}

fn read_resource(store: &TaskStore, uri: &str) -> Result<Value, (i64, String)> {
    let today = today_local();
    let data = match uri {
        "tasks://today" => {
            let view = store.get_today(today).map_err(|e| (-32603, e.to_string()))?;
            json!(view)
        }
        "tasks://inbox" => {
            let tasks = store.list_inbox().map_err(|e| (-32603, e.to_string()))?;
            json!({ "tasks": tasks })
        }
        "tasks://structure" => {
            let s = store.get_structure().map_err(|e| (-32603, e.to_string()))?;
            json!(s)
        }
        "tasks://eisenhower" => {
            let m = store
                .get_eisenhower_matrix()
                .map_err(|e| (-32603, e.to_string()))?;
            json!(m)
        }
        "tasks://habits" => {
            let h = store
                .list_habits_with_stats(today, false)
                .map_err(|e| (-32603, e.to_string()))?;
            json!({ "habits": h })
        }
        "tasks://countdowns" => {
            let c = store
                .list_countdowns(today)
                .map_err(|e| (-32603, e.to_string()))?;
            json!({ "countdowns": c })
        }
        "tasks://focus" => {
            let f = store
                .get_focus_overview(today)
                .map_err(|e| (-32603, e.to_string()))?;
            json!(f)
        }
        _ => return Err((-32602, format!("Recurso desconhecido: {uri}"))),
    };

    let text = serde_json::to_string_pretty(&data).unwrap_or_else(|_| data.to_string());
    Ok(json!({
        "contents": [{
            "uri": uri,
            "mimeType": "application/json",
            "text": text
        }]
    }))
}

fn resource_definitions() -> Value {
    json!([
        {
            "uri": "tasks://today",
            "name": "Hoje",
            "description": "Tarefas planejadas para hoje, atrasadas e alertas de Prazo",
            "mimeType": "application/json"
        },
        {
            "uri": "tasks://inbox",
            "name": "Inbox",
            "description": "Tarefas capturadas no Inbox aguardando organização",
            "mimeType": "application/json"
        },
        {
            "uri": "tasks://structure",
            "name": "Estrutura",
            "description": "Áreas, Projetos (com subprojetos e progresso), Seções e Tags",
            "mimeType": "application/json"
        },
        {
            "uri": "tasks://eisenhower",
            "name": "Matriz de Eisenhower",
            "description": "Tarefas abertas agrupadas nos 4 quadrantes (P1 a P4)",
            "mimeType": "application/json"
        },
        {
            "uri": "tasks://habits",
            "name": "Hábitos",
            "description": "Hábitos ativos com Check-ins de hoje, streaks e consistência dos últimos 30 dias",
            "mimeType": "application/json"
        },
        {
            "uri": "tasks://countdowns",
            "name": "Countdowns",
            "description": "Marcos temporais regressivos/progressivos e Prazos espelhados",
            "mimeType": "application/json"
        },
        {
            "uri": "tasks://focus",
            "name": "Foco (Pomodoro)",
            "description": "Sessão ativa, configurações de Pomodoro e estatísticas de tempo focado por Área e Projeto",
            "mimeType": "application/json"
        }
    ])
}

fn is_known_tool(name: &str) -> bool {
    matches!(
        name,
        "get_today"
            | "list_tasks"
            | "quick_add_task"
            | "create_task"
            | "update_task"
            | "complete_task"
            | "reopen_task"
            | "cancel_task"
            | "soft_delete_task"
            | "restore_task"
            | "manage_checklist"
            | "list_structure"
            | "rename_area"
            | "rename_section"
            | "reopen_project"
            | "create_area"
            | "soft_delete_area"
            | "restore_area"
            | "create_project"
            | "update_project"
            | "soft_delete_project"
            | "restore_project"
            | "create_section"
            | "soft_delete_section"
            | "restore_section"
            | "restore_checklist_item"
            | "restore_habit_checkin"
            | "complete_project"
            | "get_eisenhower_matrix"
            | "list_habits"
            | "create_habit"
            | "update_habit"
            | "checkin_habit"
            | "clear_habit_checkin"
            | "soft_delete_habit"
            | "restore_habit"
            | "get_focus_overview"
            | "update_focus_settings"
            | "start_focus_session"
            | "pause_focus_session"
            | "resume_focus_session"
            | "finish_focus_session"
            | "log_focus_session"
            | "list_countdowns"
            | "create_countdown"
            | "update_countdown"
            | "soft_delete_countdown"
            | "restore_countdown"
    )
}

fn tool_definitions() -> Value {
    let _ = (ScheduleState::Inbox, TimeBlock { start_minute: 0, duration_minutes: 30 });
    json!([
        {
            "name": "get_today",
            "description": "Retorna a visão Hoje (tarefas atrasadas, planejadas para hoje, alertas de Prazo próximo e contadores da barra lateral).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "date": { "type": "string", "description": "Data opcional YYYY-MM-DD (padrão: hoje local)" }
                }
            }
        },
        {
            "name": "list_tasks",
            "description": "Lista tarefas por visão (inbox, today, upcoming, anytime, someday, logbook, trash), por projeto, área, tag ou busca textual.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "view": { "type": "string", "enum": ["inbox", "today", "upcoming", "anytime", "someday", "logbook", "trash"] },
                    "project_id": { "type": "string" },
                    "area_id": { "type": "string" },
                    "tag": { "type": "string" },
                    "query": { "type": "string" },
                    "include_completed": { "type": "boolean" }
                }
            }
        },
        {
            "name": "quick_add_task",
            "description": "Cria uma Tarefa a partir de texto em linguagem natural PT-BR ou inglês (ex: 'Revisar seção 3 amanhã 14h-16h prazo sexta p1 #Mestrado/Dissertação @escrita').",
            "inputSchema": {
                "type": "object",
                "required": ["text"],
                "properties": {
                    "text": { "type": "string" },
                    "create_missing_projects": { "type": "boolean", "description": "Se true, cria projetos/seções mencionados no texto caso ainda não existam." }
                }
            }
        },
        {
            "name": "create_task",
            "description": "Cria uma Tarefa com campos estruturados explícitos (Data planejada, Bloco de tempo, Prazo, Prioridade P1-P4, Projeto, Seção, Tags e Checklist).",
            "inputSchema": {
                "type": "object",
                "required": ["title"],
                "properties": {
                    "title": { "type": "string" },
                    "notes": { "type": "string" },
                    "priority": { "type": "string", "enum": ["p1", "p2", "p3", "p4"] },
                    "schedule_state": { "type": "string", "enum": ["inbox", "anytime", "someday", "scheduled"] },
                    "planned_date": { "type": "string", "description": "YYYY-MM-DD" },
                    "time_block": {
                        "type": "object",
                        "properties": {
                            "start_minute": { "type": "integer" },
                            "duration_minutes": { "type": "integer" }
                        }
                    },
                    "deadline": { "type": "string", "description": "YYYY-MM-DD" },
                    "recurrence": {
                        "type": "object",
                        "description": "{ kind: 'daily' } | { kind: 'weekly', weekdays: [1..7] } | { kind: 'monthly_day', day: 1..31 } | { kind: 'interval_days', days: N } | { kind: 'after_completion_days', days: N }"
                    },
                    "area_id": { "type": "string" },
                    "project_id": { "type": "string" },
                    "section_id": { "type": "string" },
                    "tag_names": { "type": "array", "items": { "type": "string" } },
                    "checklist_titles": { "type": "array", "items": { "type": "string" } }
                }
            }
        },
        {
            "name": "update_task",
            "description": "Atualiza campos de uma Tarefa existente (passar null em campos opcionais limpa o valor).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "title": { "type": "string" },
                    "notes": { "type": "string" },
                    "priority": { "type": "string", "enum": ["p1", "p2", "p3", "p4"] },
                    "schedule_state": { "type": "string", "enum": ["inbox", "anytime", "someday", "scheduled"] },
                    "planned_date": { "type": ["string", "null"] },
                    "time_block": { "type": ["object", "null"] },
                    "deadline": { "type": ["string", "null"] },
                    "recurrence": { "type": ["object", "null"] },
                    "project_id": { "type": ["string", "null"] },
                    "area_id": { "type": ["string", "null"] },
                    "section_id": { "type": ["string", "null"] },
                    "tag_names": { "type": "array", "items": { "type": "string" } }
                }
            }
        },
        {
            "name": "complete_task",
            "description": "Marca uma Tarefa como concluída (idempotente). Se possuir Regra de recorrência, cria exatamente uma próxima ocorrência.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "date": { "type": "string", "description": "Data local opcional YYYY-MM-DD" }
                }
            }
        },
        {
            "name": "reopen_task",
            "description": "Reabre uma Tarefa concluída ou cancelada.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "cancel_task",
            "description": "Marca uma Tarefa como cancelada (preservada no Registro).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "soft_delete_task",
            "description": "Move uma Tarefa para a Lixeira (soft-delete seguro; nunca remove definitivamente via MCP).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "restore_task",
            "description": "Restaura uma Tarefa da Lixeira.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "manage_checklist",
            "description": "Adiciona, alterna ou remove um passo do Checklist de uma Tarefa.",
            "inputSchema": {
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["add", "toggle", "delete"] },
                    "task_id": { "type": "string" },
                    "title": { "type": "string" },
                    "item_id": { "type": "string" }
                }
            }
        },
        {
            "name": "list_structure",
            "description": "Lista todas as Áreas, Projetos ativos (incluindo subprojetos e progresso), Seções e Tags.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "include_completed": { "type": "boolean", "description": "Inclui também Projetos concluídos" }
                }
            }
        },
        {
            "name": "rename_area",
            "description": "Renomeia uma Área.",
            "inputSchema": {
                "type": "object",
                "required": ["id", "name"],
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" }
                }
            }
        },
        {
            "name": "rename_section",
            "description": "Renomeia uma Seção.",
            "inputSchema": {
                "type": "object",
                "required": ["id", "name"],
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" }
                }
            }
        },
        {
            "name": "reopen_project",
            "description": "Reabre um Projeto concluído (as Tarefas concluídas com ele continuam concluídas).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" }
                }
            }
        },
        {
            "name": "create_area",
            "description": "Cria uma nova Área contínua de responsabilidade.",
            "inputSchema": {
                "type": "object",
                "required": ["name"],
                "properties": { "name": { "type": "string" } }
            }
        },
        {
            "name": "soft_delete_area",
            "description": "Move uma Área e seus itens vinculados para a Lixeira (soft-delete seguro em lote).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "restore_area",
            "description": "Restaura uma Área da Lixeira junto com o lote excluído com ela.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "create_project",
            "description": "Cria um Projeto finito (solto, dentro de uma Área ou como Projeto filho de no máximo 1 nível), com suporte a tags e estado Algum dia.",
            "inputSchema": {
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": { "type": "string" },
                    "notes": { "type": "string" },
                    "area_id": { "type": "string" },
                    "parent_project_id": { "type": "string" },
                    "deadline": { "type": "string", "description": "YYYY-MM-DD" },
                    "schedule_state": { "type": "string", "enum": ["anytime", "someday"] },
                    "tag_names": { "type": "array", "items": { "type": "string" } }
                }
            }
        },
        {
            "name": "update_project",
            "description": "Atualiza um Projeto (nome, notas, área, projeto pai respeitando 1 nível, prazo, estado Algum dia ou tags).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "notes": { "type": "string" },
                    "area_id": { "type": ["string", "null"] },
                    "parent_project_id": { "type": ["string", "null"] },
                    "deadline": { "type": ["string", "null"] },
                    "schedule_state": { "type": "string", "enum": ["anytime", "someday"] },
                    "tag_names": { "type": "array", "items": { "type": "string" } }
                }
            }
        },
        {
            "name": "soft_delete_project",
            "description": "Move um Projeto e seus filhos/seções/tarefas para a Lixeira (soft-delete seguro em lote).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "restore_project",
            "description": "Restaura um Projeto da Lixeira (e apenas as seções/tarefas/filhos pertencentes a ele).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "create_section",
            "description": "Cria uma Seção dentro de um Projeto.",
            "inputSchema": {
                "type": "object",
                "required": ["project_id", "name"],
                "properties": {
                    "project_id": { "type": "string" },
                    "name": { "type": "string" }
                }
            }
        },
        {
            "name": "soft_delete_section",
            "description": "Move uma Seção para a Lixeira preservando o vínculo das tarefas para restauração.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "restore_section",
            "description": "Restaura uma Seção da Lixeira.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "restore_checklist_item",
            "description": "Restaura um passo de Checklist da Lixeira.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "restore_habit_checkin",
            "description": "Restaura um Check-in de Hábito da Lixeira.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "complete_project",
            "description": "Conclui um Projeto e opcionalmente seus Projetos filhos e Tarefas abertas.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "complete_children": { "type": "boolean" }
                }
            }
        },
        {
            "name": "get_eisenhower_matrix",
            "description": "Retorna todas as Tarefas ativas distribuídas nos 4 quadrantes de Eisenhower (P1 a P4).",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_habits",
            "description": "Lista Hábitos com Check-in de hoje, streak atual, melhor streak, consistência de 30 dias e progresso semanal.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "include_archived": { "type": "boolean" },
                    "date": { "type": "string", "description": "Data opcional YYYY-MM-DD" }
                }
            }
        },
        {
            "name": "create_habit",
            "description": "Cria um Hábito (binário ou quantitativo; diário, dias da semana ou X vezes por semana; opcionalmente vinculado a uma Área).",
            "inputSchema": {
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": { "type": "string" },
                    "notes": { "type": "string" },
                    "area_id": { "type": "string" },
                    "frequency": {
                        "type": "object",
                        "description": "{ kind: 'daily' } | { kind: 'weekdays', weekdays: [1..7] } | { kind: 'times_per_week', target: 1..7 }"
                    },
                    "goal": {
                        "type": "object",
                        "description": "{ kind: 'binary' } | { kind: 'quantitative', target: number, unit: string }"
                    }
                }
            }
        },
        {
            "name": "update_habit",
            "description": "Atualiza propriedades de um Hábito existente.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "notes": { "type": "string" },
                    "area_id": { "type": ["string", "null"] },
                    "frequency": { "type": "object" },
                    "goal": { "type": "object" },
                    "archived": { "type": "boolean" }
                }
            }
        },
        {
            "name": "checkin_habit",
            "description": "Registra ou incrementa o Check-in diário de um Hábito (done, partial ou skipped).",
            "inputSchema": {
                "type": "object",
                "required": ["habit_id"],
                "properties": {
                    "habit_id": { "type": "string" },
                    "date": { "type": "string", "description": "YYYY-MM-DD (padrão: hoje)" },
                    "status": { "type": "string", "enum": ["done", "partial", "skipped"] },
                    "value": { "type": "number" },
                    "delta": { "type": "number", "description": "Incremento para metas quantitativas" },
                    "notes": { "type": "string" }
                }
            }
        },
        {
            "name": "clear_habit_checkin",
            "description": "Remove o Check-in de um Hábito em uma data específica.",
            "inputSchema": {
                "type": "object",
                "required": ["habit_id"],
                "properties": {
                    "habit_id": { "type": "string" },
                    "date": { "type": "string" }
                }
            }
        },
        {
            "name": "soft_delete_habit",
            "description": "Move um Hábito para a Lixeira (soft-delete seguro).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "restore_habit",
            "description": "Restaura um Hábito da Lixeira.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "get_focus_overview",
            "description": "Retorna sessão de foco ativa, configurações de Pomodoro, tempo focado hoje/semana, divisão por Área e Projeto e histórico recente.",
            "inputSchema": {
                "type": "object",
                "properties": { "date": { "type": "string" } }
            }
        },
        {
            "name": "update_focus_settings",
            "description": "Atualiza as durações padrão de Pomodoro (trabalho, pausa curta, pausa longa e ciclos).",
            "inputSchema": {
                "type": "object",
                "required": ["work_minutes", "short_break_minutes", "long_break_minutes", "cycles_before_long_break"],
                "properties": {
                    "work_minutes": { "type": "integer" },
                    "short_break_minutes": { "type": "integer" },
                    "long_break_minutes": { "type": "integer" },
                    "cycles_before_long_break": { "type": "integer" }
                }
            }
        },
        {
            "name": "start_focus_session",
            "description": "Inicia uma Sessão de foco (pomodoro ou stopwatch), solta ou vinculada a uma Tarefa ou Hábito.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["pomodoro", "stopwatch"] },
                    "planned_minutes": { "type": "integer" },
                    "task_id": { "type": "string" },
                    "habit_id": { "type": "string" },
                    "notes": { "type": "string" }
                }
            }
        },
        {
            "name": "pause_focus_session",
            "description": "Pausa uma Sessão de foco em andamento, persistindo o instante de pausa.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "resume_focus_session",
            "description": "Retoma uma Sessão de foco pausada.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "finish_focus_session",
            "description": "Encerra uma Sessão de foco em andamento (concluída ou interrompida). Se concluída e vinculada a um Hábito de tempo, atualiza o Check-in do dia automaticamente.",
            "inputSchema": {
                "type": "object",
                "required": ["id", "elapsed_seconds", "completed"],
                "properties": {
                    "id": { "type": "string" },
                    "elapsed_seconds": { "type": "integer" },
                    "completed": { "type": "boolean" },
                    "notes": { "type": "string" }
                }
            }
        },
        {
            "name": "log_focus_session",
            "description": "Registra manualmente uma Sessão de foco concluída (alimentando também Hábitos de tempo se vinculada).",
            "inputSchema": {
                "type": "object",
                "required": ["duration_minutes"],
                "properties": {
                    "mode": { "type": "string", "enum": ["pomodoro", "stopwatch"] },
                    "duration_minutes": { "type": "integer" },
                    "task_id": { "type": "string" },
                    "habit_id": { "type": "string" },
                    "notes": { "type": "string" }
                }
            }
        },
        {
            "name": "list_countdowns",
            "description": "Lista Countdowns ativos (regressivos/progressivos) com dias restantes/decorridos e espelhamento de Prazos.",
            "inputSchema": {
                "type": "object",
                "properties": { "date": { "type": "string" } }
            }
        },
        {
            "name": "create_countdown",
            "description": "Cria um Countdown independente ou vinculado ao Prazo de um Projeto ou Tarefa.",
            "inputSchema": {
                "type": "object",
                "required": ["title"],
                "properties": {
                    "title": { "type": "string" },
                    "notes": { "type": "string" },
                    "target_date": { "type": "string", "description": "YYYY-MM-DD (opcional se vinculado a Projeto/Tarefa com Prazo)" },
                    "direction": { "type": "string", "enum": ["down", "up"] },
                    "repeat_yearly": { "type": "boolean" },
                    "pinned": { "type": "boolean" },
                    "project_id": { "type": "string" },
                    "task_id": { "type": "string" }
                }
            }
        },
        {
            "name": "update_countdown",
            "description": "Atualiza um Countdown (título, data, direção, repetição anual, fixar no Hoje ou vínculo).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "title": { "type": "string" },
                    "notes": { "type": "string" },
                    "target_date": { "type": "string" },
                    "direction": { "type": "string", "enum": ["down", "up"] },
                    "repeat_yearly": { "type": "boolean" },
                    "pinned": { "type": "boolean" },
                    "project_id": { "type": ["string", "null"] },
                    "task_id": { "type": ["string", "null"] }
                }
            }
        },
        {
            "name": "soft_delete_countdown",
            "description": "Move um Countdown para a Lixeira (soft-delete seguro).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "restore_countdown",
            "description": "Restaura um Countdown da Lixeira.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }
        }
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_roundtrip_quick_add_today_and_soft_delete() {
        let store = TaskStore::open_in_memory().unwrap();

        let init = handle_message(
            &store,
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2024-11-05" }
            }),
        )
        .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "tasks-mcp");

        let add = handle_message(
            &store,
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "quick_add_task",
                    "arguments": {
                        "text": "Preparar seminário hoje 15h-16h p1 #Mestrado/Seminários @estudo",
                        "create_missing_projects": true
                    }
                }
            }),
        )
        .unwrap();
        assert_eq!(add["result"]["isError"], false);

        let payload: Value =
            serde_json::from_str(add["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        let task_id = payload["task"]["id"].as_str().unwrap().to_string();
        assert_eq!(payload["task"]["priority"], "p1");
        assert_eq!(payload["task"]["title"], "Preparar seminário");

        let del = handle_message(
            &store,
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "soft_delete_task",
                    "arguments": { "id": task_id }
                }
            }),
        )
        .unwrap();
        assert_eq!(del["result"]["isError"], false);
        assert_eq!(store.list_trash().unwrap().tasks.len(), 1);
    }

    #[test]
    fn mcp_phase2_habits_focus_and_countdowns() {
        let store = TaskStore::open_in_memory().unwrap();

        let h = handle_message(
            &store,
            &json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "tools/call",
                "params": {
                    "name": "create_habit",
                    "arguments": {
                        "name": "Leitura científica",
                        "frequency": { "kind": "daily" },
                        "goal": { "kind": "quantitative", "target": 30, "unit": "min" }
                    }
                }
            }),
        )
        .unwrap();
        assert_eq!(h["result"]["isError"], false);
        let h_payload: Value =
            serde_json::from_str(h["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        let habit_id = h_payload["habit"]["id"].as_str().unwrap().to_string();

        let logged = handle_message(
            &store,
            &json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "tools/call",
                "params": {
                    "name": "log_focus_session",
                    "arguments": {
                        "mode": "pomodoro",
                        "duration_minutes": 30,
                        "habit_id": habit_id
                    }
                }
            }),
        )
        .unwrap();
        assert_eq!(logged["result"]["isError"], false);
        let l_payload: Value =
            serde_json::from_str(logged["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(l_payload["habit_checkin_updated"]["status"], "done");

        let cd = handle_message(
            &store,
            &json!({
                "jsonrpc": "2.0",
                "id": 12,
                "method": "tools/call",
                "params": {
                    "name": "create_countdown",
                    "arguments": {
                        "title": "Qualificação",
                        "target_date": "2027-06-15",
                        "pinned": true
                    }
                }
            }),
        )
        .unwrap();
        assert_eq!(cd["result"]["isError"], false);
        assert_eq!(store.list_countdowns(today_local()).unwrap().len(), 1);
    }

    #[test]
    fn mcp_rejects_future_checkin_and_malformed_dates() {
        let store = TaskStore::open_in_memory().unwrap();

        let h = handle_message(
            &store,
            &json!({
                "jsonrpc": "2.0",
                "id": 20,
                "method": "tools/call",
                "params": {
                    "name": "create_habit",
                    "arguments": { "name": "Meditar" }
                }
            }),
        )
        .unwrap();
        let h_payload: Value =
            serde_json::from_str(h["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        let habit_id = h_payload["habit"]["id"].as_str().unwrap().to_string();

        let future_date = (today_local() + chrono::Duration::days(5))
            .format("%Y-%m-%d")
            .to_string();
        let future_res = handle_message(
            &store,
            &json!({
                "jsonrpc": "2.0",
                "id": 21,
                "method": "tools/call",
                "params": {
                    "name": "checkin_habit",
                    "arguments": { "habit_id": habit_id, "date": future_date }
                }
            }),
        )
        .unwrap();
        assert_eq!(future_res["result"]["isError"], true);

        let bad_date_res = handle_message(
            &store,
            &json!({
                "jsonrpc": "2.0",
                "id": 22,
                "method": "tools/call",
                "params": {
                    "name": "get_today",
                    "arguments": { "date": "2026-13-99" }
                }
            }),
        )
        .unwrap();
        assert_eq!(bad_date_res["result"]["isError"], true);
        assert!(bad_date_res["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Data inválida"));
    }

    #[test]
    fn every_advertised_tool_is_known_and_dispatched() {
        let store = TaskStore::open_in_memory().unwrap();
        for tool in tool_definitions().as_array().unwrap() {
            let name = tool["name"].as_str().unwrap();
            assert!(is_known_tool(name), "{name} ausente em is_known_tool");
            if let Err(e) = dispatch_tool(&store, name, &json!({})) {
                assert!(!e.contains("Ferramenta desconhecida"), "{name}: {e}");
            }
        }
    }

    #[test]
    fn mcp_finds_and_reopens_completed_project() {
        let store = TaskStore::open_in_memory().unwrap();
        let created = dispatch_tool(&store, "create_project", &json!({ "name": "Artigo" })).unwrap();
        let id = created["project"]["id"].as_str().unwrap();
        let completed = dispatch_tool(&store, "complete_project", &json!({ "id": id })).unwrap();
        assert_eq!(
            completed.as_object().unwrap().keys().collect::<Vec<_>>(),
            vec!["project"]
        );
        assert_eq!(completed["project"]["id"], id);
        assert_eq!(completed["project"]["status"], "completed");

        let active = dispatch_tool(&store, "list_structure", &json!({})).unwrap();
        assert!(active["projects"].as_array().unwrap().is_empty());
        let all =
            dispatch_tool(&store, "list_structure", &json!({ "include_completed": true })).unwrap();
        assert_eq!(all["projects"][0]["id"], id);

        let reopened = dispatch_tool(&store, "reopen_project", &json!({ "id": id })).unwrap();
        assert_eq!(reopened["project"]["status"], "active");

        let cascade = dispatch_tool(
            &store,
            "complete_project",
            &json!({ "id": id, "complete_children": true }),
        )
        .unwrap();
        assert_eq!(
            cascade.as_object().unwrap().keys().collect::<Vec<_>>(),
            vec!["project"]
        );
        assert_eq!(cascade["project"]["status"], "completed");
    }

    #[test]
    fn mcp_rejects_invalid_jsonrpc_envelopes() {
        let store = TaskStore::open_in_memory().unwrap();

        let no_version = handle_message(&store, &json!({ "id": 1, "method": "ping" })).unwrap();
        assert_eq!(no_version["error"]["code"], -32600);

        let empty_obj = handle_message(&store, &json!({})).unwrap();
        assert_eq!(empty_obj["error"]["code"], -32600);

        let bad_id = handle_message(
            &store,
            &json!({ "jsonrpc": "2.0", "id": true, "method": "ping" }),
        )
        .unwrap();
        assert_eq!(bad_id["error"]["code"], -32600);

        let bad_params = handle_message(
            &store,
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "ping", "params": 42 }),
        )
        .unwrap();
        assert_eq!(bad_params["error"]["code"], -32600);

        // Valid JSON-RPC 2.0 notification (no `id`) returns None.
        let notif = handle_message(
            &store,
            &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        );
        assert!(notif.is_none());
    }
}
