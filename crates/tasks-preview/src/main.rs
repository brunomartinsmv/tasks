use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{Local, NaiveDate};
use serde::Deserialize;
use serde_json::{Value, json};
use tasks_core::{
    CheckinHabitInput, CreateCountdownInput, CreateHabitInput, CreateProjectInput,
    CreateTaskInput, FinishFocusInput, FocusSettings, StartFocusInput, TaskStore,
    UpdateCountdownInput, UpdateHabitInput, UpdateProjectInput, UpdateTaskInput,
};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};
use uuid::Uuid;

const MAX_BODY_BYTES: u64 = 1024 * 1024;
const WORKER_COUNT: usize = 16;

fn today_local() -> NaiveDate {
    Local::now().date_naive()
}

struct CliOptions {
    bind: Option<String>,
    dist_dir: Option<PathBuf>,
    allowed_hosts: Vec<String>,
}

fn parse_cli_args<I: IntoIterator<Item = String>>(args: I) -> Result<CliOptions, String> {
    let mut iter = args.into_iter().skip(1);
    let mut opts = CliOptions {
        bind: None,
        dist_dir: None,
        allowed_hosts: Vec::new(),
    };
    while let Some(arg) = iter.next() {
        if let Some(v) = arg.strip_prefix("--bind=") {
            opts.bind = Some(v.to_string());
        } else if arg == "--bind" {
            opts.bind = Some(iter.next().ok_or("Faltou valor após --bind")?);
        } else if let Some(v) = arg.strip_prefix("--allow-host=") {
            opts.allowed_hosts.push(v.to_string());
        } else if arg == "--allow-host" {
            opts.allowed_hosts
                .push(iter.next().ok_or("Faltou valor após --allow-host")?);
        } else if let Some(v) = arg.strip_prefix("--dist=") {
            opts.dist_dir = Some(PathBuf::from(v));
        } else if arg == "--dist" {
            opts.dist_dir = Some(PathBuf::from(
                iter.next().ok_or("Faltou valor após --dist")?,
            ));
        } else {
            return Err(format!(
                "Argumento desconhecido: {arg}. Uso: tasks-preview [--bind HOST:PORT] [--allow-host HOST] [--dist DIR]"
            ));
        }
    }
    Ok(opts)
}

fn parse_optional_date(args: &Value, key: &str) -> Result<Option<NaiveDate>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
            .map(Some)
            .map_err(|_| format!("Data inválida em '{key}': esperado YYYY-MM-DD, recebido '{s}'")),
        Some(_) => Err(format!(
            "Campo '{key}' deve ser uma string no formato YYYY-MM-DD"
        )),
    }
}

struct PreviewConfig {
    dist_dir: PathBuf,
    canon_dist: PathBuf,
    token: String,
    allow_purge: bool,
    inject_token_in_html: bool,
    allowed_hosts: Vec<String>,
}

fn extract_host(authority: &str) -> Option<String> {
    let s = authority.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(rest) = s.strip_prefix('[') {
        let (ip_str, suffix) = rest.split_once(']')?;
        let ip: std::net::Ipv6Addr = ip_str.parse().ok()?;
        if !suffix.is_empty() {
            let port = suffix.strip_prefix(':')?;
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
        }
        return Some(ip.to_string());
    }
    if let Ok(ip) = s.parse::<std::net::Ipv6Addr>() {
        return Some(ip.to_string());
    }
    let host = match s.split_once(':') {
        Some((h, port)) => {
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            h
        }
        None => s,
    };
    if host.is_empty()
        || host.contains(':')
        || host.contains('[')
        || host.contains(']')
        || host.chars().any(char::is_whitespace)
    {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

fn is_loopback_bind(bind: &str) -> bool {
    matches!(
        extract_host(bind).as_deref(),
        Some("127.0.0.1" | "localhost" | "::1")
    )
}

fn push_allowed_host(allowed_hosts: &mut Vec<String>, raw: &str) {
    if let Some(h) = extract_host(raw)
        && !matches!(h.as_str(), "0.0.0.0" | "::")
        && !allowed_hosts.iter().any(|x| x.eq_ignore_ascii_case(&h))
    {
        allowed_hosts.push(h);
    }
}

fn build_allowed_hosts(bind: &str, env_extra: Option<&str>, cli_hosts: &[String]) -> Vec<String> {
    let mut allowed_hosts = vec!["127.0.0.1".to_string(), "localhost".to_string()];
    push_allowed_host(&mut allowed_hosts, bind);
    if let Some(extra) = env_extra {
        for h in extra.split(',') {
            push_allowed_host(&mut allowed_hosts, h);
        }
    }
    for h in cli_hosts {
        push_allowed_host(&mut allowed_hosts, h);
    }
    allowed_hosts
}

fn host_header_is_allowed(host_hdr: &str, allowed_hosts: &[String]) -> bool {
    let Some(hostname) = extract_host(host_hdr) else {
        return false;
    };
    allowed_hosts
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(&hostname))
}

fn main() {
    let cli = match parse_cli_args(std::env::args()) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("tasks-preview: {err}");
            std::process::exit(2);
        }
    };
    let bind = cli
        .bind
        .or_else(|| std::env::var("TASKS_PREVIEW_BIND").ok())
        .unwrap_or_else(|| "127.0.0.1:1421".into());
    let dist_dir = cli
        .dist_dir
        .or_else(|| std::env::var("TASKS_DIST_DIR").ok().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("apps/desktop/dist"));
    let canon_dist = std::fs::canonicalize(&dist_dir).unwrap_or_else(|_| dist_dir.clone());
    let token = std::env::var("TASKS_PREVIEW_TOKEN")
        .ok()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let allow_purge = std::env::var("TASKS_PREVIEW_ALLOW_PURGE")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    // Only auto-inject the token into HTML when bound strictly to loopback.
    // On LAN/Tailscale, the user opens the URL with `#token=<token>` so unauthenticated LAN peers cannot scrape it via `GET /`.
    let loopback = is_loopback_bind(&bind);
    let allowed_hosts = build_allowed_hosts(
        &bind,
        std::env::var("TASKS_PREVIEW_ALLOWED_HOSTS").ok().as_deref(),
        &cli.allowed_hosts,
    );

    let store = match TaskStore::open_default() {
        Ok(s) => Arc::new(Mutex::new(s)),
        Err(err) => {
            eprintln!("tasks-preview: failed to open database: {err}");
            std::process::exit(1);
        }
    };

    let server = match Server::http(&bind) {
        Ok(s) => Arc::new(s),
        Err(err) => {
            eprintln!("tasks-preview: failed to bind {bind}: {err}");
            std::process::exit(1);
        }
    };

    let cfg = Arc::new(PreviewConfig {
        dist_dir,
        canon_dist,
        token,
        allow_purge,
        inject_token_in_html: loopback,
        allowed_hosts,
    });

    if loopback {
        eprintln!(
            "tasks-preview listening on http://{bind} (loopback mode, serving {})",
            cfg.dist_dir.display()
        );
    } else {
        eprintln!(
            "tasks-preview listening on http://{bind}/#token={} (network mode, allowed hosts: {:?})",
            cfg.token, cfg.allowed_hosts
        );
        if matches!(extract_host(&bind).as_deref(), Some("0.0.0.0" | "::"))
            && cfg.allowed_hosts.len() <= 2
        {
            eprintln!(
                "Aviso: usando endereço curinga ({bind}) sem --allow-host ou TASKS_PREVIEW_ALLOWED_HOSTS; acessos remotos receberão HTTP 421 até autorizar o IP/hostname."
            );
        }
    }

    // Bounded worker pool prevents unbounded thread creation from unauthenticated LAN requests.
    let mut handles = Vec::with_capacity(WORKER_COUNT);
    for _ in 0..WORKER_COUNT {
        let server = Arc::clone(&server);
        let store = Arc::clone(&store);
        let cfg = Arc::clone(&cfg);
        handles.push(std::thread::spawn(move || {
            while let Ok(req) = server.recv() {
                if !host_is_allowed(&req, &cfg) {
                    let _ = req.respond(json_response(
                        421,
                        &json!({ "error": "Host não autorizado" }),
                    ));
                    continue;
                }
                let url = req.url().split('?').next().unwrap_or("/").to_string();
                if let Some(cmd) = url.strip_prefix("/api/") {
                    handle_api(&store, &cfg, cmd, req);
                } else {
                    serve_static(&cfg, &url, req);
                }
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
}

fn with_security_headers<R: Read>(resp: Response<R>) -> Response<R> {
    let xfo = Header::from_bytes(&b"X-Frame-Options"[..], &b"DENY"[..]).unwrap();
    let xcto = Header::from_bytes(&b"X-Content-Type-Options"[..], &b"nosniff"[..]).unwrap();
    resp.with_header(xfo).with_header(xcto)
}

fn json_response(status: u16, value: &Value) -> Response<std::io::Cursor<Vec<u8>>> {
    let body = serde_json::to_vec(value).unwrap_or_default();
    let header =
        Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap();
    with_security_headers(
        Response::from_data(body)
            .with_status_code(StatusCode(status))
            .with_header(header),
    )
}

fn find_header<'a>(req: &'a Request, name: &str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

fn host_is_allowed(req: &Request, cfg: &PreviewConfig) -> bool {
    find_header(req, "Host")
        .is_some_and(|host_hdr| host_header_is_allowed(host_hdr, &cfg.allowed_hosts))
}

fn origin_matches_host(req: &Request) -> bool {
    let Some(origin) = find_header(req, "Origin") else {
        return true;
    };
    let Some(host) = find_header(req, "Host") else {
        return false;
    };
    let origin_host = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .unwrap_or("")
        .split('/')
        .next()
        .unwrap_or("");
    origin_host.eq_ignore_ascii_case(host)
}

fn html_escape_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn handle_api(store: &Mutex<TaskStore>, cfg: &PreviewConfig, cmd: &str, mut req: Request) {
    if !origin_matches_host(&req) {
        let _ = req.respond(json_response(
            403,
            &json!({ "error": "Origem cross-site bloqueada" }),
        ));
        return;
    }

    let provided_token = find_header(&req, "X-Tasks-Token").unwrap_or("");
    if provided_token != cfg.token {
        let _ = req.respond(json_response(
            401,
            &json!({ "error": "Token de sessão ausente ou inválido" }),
        ));
        return;
    }

    if *req.method() == Method::Get {
        if cmd == "revision" {
            let guard = store.lock().unwrap_or_else(|e| e.into_inner());
            match guard.db_revision() {
                Ok((dv, rev)) => {
                    let _ = req.respond(json_response(
                        200,
                        &json!({ "data_version": dv, "revision": rev }),
                    ));
                }
                Err(e) => {
                    let _ = req.respond(json_response(500, &json!({ "error": e.to_string() })));
                }
            }
        } else {
            let _ = req.respond(json_response(
                405,
                &json!({ "error": "Use POST com application/json para comandos /api/*" }),
            ));
        }
        return;
    }

    if *req.method() != Method::Post {
        let _ = req.respond(json_response(
            405,
            &json!({ "error": "Método HTTP não permitido" }),
        ));
        return;
    }

    let ct = find_header(&req, "Content-Type").unwrap_or("");
    if !ct.to_ascii_lowercase().starts_with("application/json") {
        let _ = req.respond(json_response(
            415,
            &json!({ "error": "Content-Type application/json obrigatório" }),
        ));
        return;
    }

    if !cfg.allow_purge
        && matches!(
            cmd,
            "purge_task"
                | "purge_project"
                | "purge_area"
                | "purge_section"
                | "purge_checklist_item"
                | "purge_habit"
                | "purge_habit_checkin"
                | "purge_countdown"
                | "empty_trash"
        )
    {
        let _ = req.respond(json_response(
            403,
            &json!({ "error": "Exclusão permanente desativada no modo preview (use TASKS_PREVIEW_ALLOW_PURGE=1 ou o app desktop)" }),
        ));
        return;
    }

    let mut body = String::new();
    let mut limited = req.as_reader().take(MAX_BODY_BYTES + 1);
    if let Err(e) = limited.read_to_string(&mut body) {
        let _ = req.respond(json_response(
            400,
            &json!({ "error": format!("Erro lendo corpo: {e}") }),
        ));
        return;
    }
    if (body.len() as u64) > MAX_BODY_BYTES {
        let _ = req.respond(json_response(413, &json!({ "error": "Corpo excede 1 MiB" })));
        return;
    }

    let args: Value = if body.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(&body) {
            Ok(v) => v,
            Err(e) => {
                let _ = req.respond(json_response(
                    400,
                    &json!({ "error": format!("JSON inválido: {e}") }),
                ));
                return;
            }
        }
    };

    let outcome = catch_unwind(AssertUnwindSafe(|| dispatch(store, cmd, &args)));
    match outcome {
        Ok(Ok(val)) => {
            let _ = req.respond(json_response(200, &val));
        }
        Ok(Err(err)) => {
            let _ = req.respond(json_response(400, &json!({ "error": err })));
        }
        Err(_) => {
            let _ = req.respond(json_response(
                500,
                &json!({ "error": "Erro interno inesperado" }),
            ));
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuickAddArgs {
    text: String,
    #[serde(default)]
    ignored_raws: Vec<String>,
    #[serde(flatten)]
    defaults: tasks_nlp::QuickAddDefaults,
}

fn dispatch(store_mutex: &Mutex<TaskStore>, cmd: &str, args: &Value) -> Result<Value, String> {
    let today = today_local();
    let map_err = |e: tasks_core::DomainError| e.to_string();

    if cmd == "parse_quick_input" {
        let text = args.get("text").and_then(Value::as_str).unwrap_or("");
        let ignored_raws: Vec<String> = match args.get("ignoredRaws") {
            None | Some(Value::Null) => Vec::new(),
            Some(v) => serde_json::from_value(v.clone()).map_err(|e| e.to_string())?,
        };
        return Ok(json!(tasks_nlp::parse_with_ignored_raws(
            text,
            today,
            &ignored_raws
        )));
    }

    if cmd == "quick_add_task" {
        let qa: QuickAddArgs =
            serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
        let parsed = tasks_nlp::parse_with_ignored_raws(&qa.text, today, &qa.ignored_raws);
        let store = store_mutex.lock().unwrap_or_else(|e| e.into_inner());
        let task =
            tasks_nlp::quick_add_parsed(&store, &qa.text, &parsed, qa.defaults).map_err(map_err)?;
        return Ok(json!(task));
    }

    let store = store_mutex.lock().unwrap_or_else(|e| e.into_inner());
    match cmd {
        "get_today" => Ok(json!(store.get_today(today).map_err(map_err)?)),
        "get_structure" => Ok(json!(store.get_structure().map_err(map_err)?)),
        "get_sidebar_counts" => Ok(json!(store.get_sidebar_counts(today).map_err(map_err)?)),
        "list_tasks_by_view" => {
            let view = args.get("view").and_then(Value::as_str).unwrap_or("inbox");
            let id = args.get("id").and_then(Value::as_str);
            let include_completed = args
                .get("includeCompleted")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Ok(json!(
                store
                    .list_tasks_by_view(view, id, include_completed, today)
                    .map_err(map_err)?
            ))
        }
        "get_eisenhower" => Ok(json!(store.get_eisenhower_matrix().map_err(map_err)?)),
        "list_trash" => Ok(json!(store.list_trash().map_err(map_err)?)),
        "create_task" => {
            let input: CreateTaskInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or_default())
                    .map_err(|e| e.to_string())?;
            Ok(json!(store.create_task(input).map_err(map_err)?))
        }
        "update_task" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            let input: UpdateTaskInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or_default())
                    .map_err(|e| e.to_string())?;
            Ok(json!(store.update_task(id, input).map_err(map_err)?))
        }
        "complete_task" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            Ok(json!(store.complete_task(id, today).map_err(map_err)?))
        }
        "reopen_task" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            Ok(json!(store.reopen_task(id).map_err(map_err)?))
        }
        "soft_delete_task" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            store.soft_delete_task(id).map_err(map_err)?;
            Ok(json!(null))
        }
        "restore_task" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            Ok(json!(store.restore_task(id).map_err(map_err)?))
        }
        "purge_task" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            store.purge_task(id).map_err(map_err)?;
            Ok(json!(null))
        }
        "empty_trash" => {
            store.empty_trash().map_err(map_err)?;
            Ok(json!(null))
        }
        "add_checklist_item" => {
            let task_id = args.get("taskId").and_then(Value::as_str).ok_or("taskId ausente")?;
            let title = args.get("title").and_then(Value::as_str).ok_or("title ausente")?;
            Ok(json!(store.add_checklist_item(task_id, title).map_err(map_err)?))
        }
        "toggle_checklist_item" => {
            let item_id = args.get("itemId").and_then(Value::as_str).ok_or("itemId ausente")?;
            Ok(json!(store.toggle_checklist_item(item_id).map_err(map_err)?))
        }
        "delete_checklist_item" => {
            let item_id = args.get("itemId").and_then(Value::as_str).ok_or("itemId ausente")?;
            store.delete_checklist_item(item_id).map_err(map_err)?;
            Ok(json!(null))
        }
        "restore_checklist_item" => {
            let item_id = args.get("itemId").and_then(Value::as_str).ok_or("itemId ausente")?;
            Ok(json!(store.restore_checklist_item(item_id).map_err(map_err)?))
        }
        "purge_checklist_item" => {
            let item_id = args.get("itemId").and_then(Value::as_str).ok_or("itemId ausente")?;
            store.purge_checklist_item(item_id).map_err(map_err)?;
            Ok(json!(null))
        }
        "create_area" => {
            let name = args.get("name").and_then(Value::as_str).ok_or("name ausente")?;
            Ok(json!(store.create_area(name).map_err(map_err)?))
        }
        "rename_area" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            let name = args.get("name").and_then(Value::as_str).ok_or("name ausente")?;
            Ok(json!(store.rename_area(id, name).map_err(map_err)?))
        }
        "soft_delete_area" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            store.soft_delete_area(id).map_err(map_err)?;
            Ok(json!(null))
        }
        "restore_area" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            Ok(json!(store.restore_area(id).map_err(map_err)?))
        }
        "purge_area" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            store.purge_area(id).map_err(map_err)?;
            Ok(json!(null))
        }
        "create_project" => {
            let input: CreateProjectInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or_default())
                    .map_err(|e| e.to_string())?;
            Ok(json!(store.create_project(input).map_err(map_err)?))
        }
        "update_project" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            let input: UpdateProjectInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or_default())
                    .map_err(|e| e.to_string())?;
            Ok(json!(store.update_project(id, input).map_err(map_err)?))
        }
        "complete_project" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            let complete_children = args
                .get("completeChildren")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Ok(json!(
                store
                    .complete_project_cascade_at(id, complete_children, today)
                    .map_err(map_err)?
            ))
        }
        "undo_project_completion" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            let project_ids: Vec<String> = match args.get("projectIds") {
                None | Some(Value::Null) => Vec::new(),
                Some(v) => serde_json::from_value(v.clone()).map_err(|e| e.to_string())?,
            };
            let task_ids: Vec<String> = match args.get("taskIds") {
                None | Some(Value::Null) => Vec::new(),
                Some(v) => serde_json::from_value(v.clone()).map_err(|e| e.to_string())?,
            };
            Ok(json!(
                store
                    .undo_project_completion(id, &project_ids, &task_ids)
                    .map_err(map_err)?
            ))
        }
        "reopen_project" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            Ok(json!(store.reopen_project(id).map_err(map_err)?))
        }
        "list_completed_projects" => Ok(json!(store.list_completed_projects().map_err(map_err)?)),
        "soft_delete_project" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            store.soft_delete_project(id).map_err(map_err)?;
            Ok(json!(null))
        }
        "restore_project" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            Ok(json!(store.restore_project(id).map_err(map_err)?))
        }
        "purge_project" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            store.purge_project(id).map_err(map_err)?;
            Ok(json!(null))
        }
        "create_section" => {
            let project_id = args
                .get("projectId")
                .and_then(Value::as_str)
                .ok_or("projectId ausente")?;
            let name = args.get("name").and_then(Value::as_str).ok_or("name ausente")?;
            Ok(json!(store.create_section(project_id, name).map_err(map_err)?))
        }
        "rename_section" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            let name = args.get("name").and_then(Value::as_str).ok_or("name ausente")?;
            Ok(json!(store.rename_section(id, name).map_err(map_err)?))
        }
        "soft_delete_section" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            store.soft_delete_section(id).map_err(map_err)?;
            Ok(json!(null))
        }
        "restore_section" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            Ok(json!(store.restore_section(id).map_err(map_err)?))
        }
        "purge_section" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            store.purge_section(id).map_err(map_err)?;
            Ok(json!(null))
        }
        "list_habits" => {
            let include_archived = args
                .get("includeArchived")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Ok(json!(
                store
                    .list_habits_with_stats(today, include_archived)
                    .map_err(map_err)?
            ))
        }
        "create_habit" => {
            let input: CreateHabitInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or_default())
                    .map_err(|e| e.to_string())?;
            Ok(json!(store.create_habit(input).map_err(map_err)?))
        }
        "update_habit" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            let input: UpdateHabitInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or_default())
                    .map_err(|e| e.to_string())?;
            Ok(json!(store.update_habit(id, input).map_err(map_err)?))
        }
        "checkin_habit" => {
            let input: CheckinHabitInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or_default())
                    .map_err(|e| e.to_string())?;
            Ok(json!(store.checkin_habit(input, today).map_err(map_err)?))
        }
        "clear_habit_checkin" => {
            let habit_id = args.get("habitId").and_then(Value::as_str).ok_or("habitId ausente")?;
            let date = parse_optional_date(args, "date")?.unwrap_or(today);
            store.clear_habit_checkin(habit_id, date).map_err(map_err)?;
            Ok(json!(null))
        }
        "restore_habit_checkin" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            Ok(json!(store.restore_habit_checkin(id).map_err(map_err)?))
        }
        "purge_habit_checkin" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            store.purge_habit_checkin(id).map_err(map_err)?;
            Ok(json!(null))
        }
        "soft_delete_habit" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            store.soft_delete_habit(id).map_err(map_err)?;
            Ok(json!(null))
        }
        "restore_habit" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            Ok(json!(store.restore_habit(id).map_err(map_err)?))
        }
        "purge_habit" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            store.purge_habit(id).map_err(map_err)?;
            Ok(json!(null))
        }
        "get_focus_overview" => Ok(json!(store.get_focus_overview(today).map_err(map_err)?)),
        "update_focus_settings" => {
            let settings: FocusSettings =
                serde_json::from_value(args.get("settings").cloned().unwrap_or_default())
                    .map_err(|e| e.to_string())?;
            Ok(json!(store.update_focus_settings(settings).map_err(map_err)?))
        }
        "start_focus_session" => {
            let input: StartFocusInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or_default())
                    .map_err(|e| e.to_string())?;
            Ok(json!(store.start_focus_session(input, today).map_err(map_err)?))
        }
        "pause_focus_session" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            Ok(json!(store.pause_focus_session(id).map_err(map_err)?))
        }
        "resume_focus_session" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            Ok(json!(store.resume_focus_session(id).map_err(map_err)?))
        }
        "finish_focus_session" => {
            let input: FinishFocusInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or_default())
                    .map_err(|e| e.to_string())?;
            Ok(json!(store.finish_focus_session(input, today).map_err(map_err)?))
        }
        "list_countdowns" => Ok(json!(store.list_countdowns(today).map_err(map_err)?)),
        "create_countdown" => {
            let input: CreateCountdownInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or_default())
                    .map_err(|e| e.to_string())?;
            Ok(json!(store.create_countdown(input, today).map_err(map_err)?))
        }
        "update_countdown" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            let input: UpdateCountdownInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or_default())
                    .map_err(|e| e.to_string())?;
            Ok(json!(store.update_countdown(id, input, today).map_err(map_err)?))
        }
        "soft_delete_countdown" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            store.soft_delete_countdown(id).map_err(map_err)?;
            Ok(json!(null))
        }
        "restore_countdown" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            Ok(json!(store.restore_countdown(id, today).map_err(map_err)?))
        }
        "purge_countdown" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("id ausente")?;
            store.purge_countdown(id).map_err(map_err)?;
            Ok(json!(null))
        }
        other => Err(format!("Comando desconhecido: {other}")),
    }
}

fn serve_static(cfg: &PreviewConfig, url: &str, req: Request) {
    let rel = url.trim_start_matches('/');
    if rel.contains("..") {
        let _ = req.respond(with_security_headers(
            Response::from_string("Forbidden").with_status_code(403),
        ));
        return;
    }

    let dist_dir: &Path = &cfg.dist_dir;
    let candidate = if rel.is_empty() {
        dist_dir.join("index.html")
    } else {
        let p = dist_dir.join(rel);
        if p.is_file() {
            p
        } else {
            dist_dir.join("index.html")
        }
    };

    let Ok(canon) = std::fs::canonicalize(&candidate) else {
        let _ = req.respond(with_security_headers(
            Response::from_string("Not Found").with_status_code(404),
        ));
        return;
    };
    if !canon.starts_with(&cfg.canon_dist) {
        let _ = req.respond(with_security_headers(
            Response::from_string("Forbidden").with_status_code(403),
        ));
        return;
    }

    match std::fs::read(&canon) {
        Ok(mut bytes) => {
            let ext = canon.extension().and_then(|s| s.to_str());
            if ext == Some("html")
                && cfg.inject_token_in_html
                && let Ok(html) = String::from_utf8(bytes.clone())
            {
                let safe_tok = html_escape_attr(&cfg.token);
                let meta = format!(r#"<meta name="tasks-preview-token" content="{safe_tok}" />"#);
                let injected = html.replacen("</head>", &format!("  {meta}\n  </head>"), 1);
                bytes = injected.into_bytes();
            }
            let mime = match ext {
                Some("html") => "text/html; charset=utf-8",
                Some("js") => "application/javascript; charset=utf-8",
                Some("css") => "text/css; charset=utf-8",
                Some("svg") => "image/svg+xml",
                Some("png") => "image/png",
                Some("json") => "application/json; charset=utf-8",
                _ => "application/octet-stream",
            };
            let header = Header::from_bytes(&b"Content-Type"[..], mime.as_bytes()).unwrap();
            let _ = req.respond(with_security_headers(
                Response::from_data(bytes).with_header(header),
            ));
        }
        Err(_) => {
            let _ = req.respond(with_security_headers(
                Response::from_string("Not Found").with_status_code(404),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_habit_checkin_rejects_malformed_date_without_touching_today() {
        let store = Mutex::new(TaskStore::open_in_memory().unwrap());
        let created = dispatch(
            &store,
            "create_habit",
            &json!({ "input": { "name": "Ler" } }),
        )
        .unwrap();
        let habit_id = created["id"].as_str().unwrap().to_string();

        dispatch(
            &store,
            "checkin_habit",
            &json!({ "input": { "habit_id": habit_id } }),
        )
        .unwrap();

        let err = dispatch(
            &store,
            "clear_habit_checkin",
            &json!({ "habitId": habit_id, "date": "2026-99-99" }),
        )
        .unwrap_err();
        assert!(err.contains("Data inválida"));

        // Today's check-in must still be present!
        let habits = dispatch(&store, "list_habits", &json!({})).unwrap();
        assert_eq!(habits[0]["today_checkin"]["status"], "done");
    }

    #[test]
    fn parses_cli_bind_and_allow_host_flags() {
        let opts = parse_cli_args(vec![
            "tasks-preview".into(),
            "--bind".into(),
            "0.0.0.0:1421".into(),
            "--allow-host".into(),
            "100.75.236.13".into(),
            "--allow-host=macbook.local".into(),
        ])
        .unwrap();
        assert_eq!(opts.bind.as_deref(), Some("0.0.0.0:1421"));
        assert_eq!(
            opts.allowed_hosts,
            vec!["100.75.236.13".to_string(), "macbook.local".to_string()]
        );
    }

    #[test]
    fn purge_rejects_active_task_in_preview_dispatch() {
        let store = Mutex::new(TaskStore::open_in_memory().unwrap());
        let t = dispatch(
            &store,
            "create_task",
            &json!({ "input": { "title": "Ativa" } }),
        )
        .unwrap();
        let id = t["id"].as_str().unwrap();
        let err = dispatch(&store, "purge_task", &json!({ "id": id })).unwrap_err();
        assert!(err.contains("Conflito"));
    }

    #[test]
    fn complete_and_undo_project_completion_roundtrip_in_preview() {
        let store = Mutex::new(TaskStore::open_in_memory().unwrap());
        let parent = dispatch(
            &store,
            "create_project",
            &json!({ "input": { "name": "Mestrado" } }),
        )
        .unwrap();
        let parent_id = parent["id"].as_str().unwrap();
        let child = dispatch(
            &store,
            "create_project",
            &json!({ "input": { "name": "Cap 1", "parent_project_id": parent_id } }),
        )
        .unwrap();
        let child_id = child["id"].as_str().unwrap();
        let task = dispatch(
            &store,
            "create_task",
            &json!({ "input": { "title": "Escrever", "project_id": child_id } }),
        )
        .unwrap();
        let task_id = task["id"].as_str().unwrap();

        let done = dispatch(
            &store,
            "complete_project",
            &json!({ "id": parent_id, "completeChildren": true }),
        )
        .unwrap();
        assert_eq!(done["project"]["status"], "completed");
        assert_eq!(done["completed_project_ids"], json!([child_id]));
        assert_eq!(done["completed_task_ids"], json!([task_id]));

        let undone = dispatch(
            &store,
            "undo_project_completion",
            &json!({
                "id": parent_id,
                "projectIds": done["completed_project_ids"],
                "taskIds": done["completed_task_ids"],
            }),
        )
        .unwrap();
        assert_eq!(undone["status"], "active");

        let tasks = dispatch(
            &store,
            "list_tasks_by_view",
            &json!({ "view": "project", "id": child_id }),
        )
        .unwrap();
        assert_eq!(tasks.as_array().unwrap().len(), 1);
        assert_eq!(tasks[0]["id"], task_id);
        assert_eq!(tasks[0]["status"], "open");
    }

    #[test]
    fn ipv6_loopback_and_host_allowlist_are_validated_strictly() {
        assert!(is_loopback_bind("127.0.0.1:1421"));
        assert!(is_loopback_bind("localhost:1421"));
        assert!(is_loopback_bind("[::1]:1421"));
        assert!(!is_loopback_bind("[::]:1421"));
        assert!(!is_loopback_bind("[fd7a::1]:1421"));

        let loopback_hosts = build_allowed_hosts("[::1]:1421", None, &[]);
        assert!(host_header_is_allowed("[::1]:1421", &loopback_hosts));
        assert!(host_header_is_allowed("[0:0::1]:1421", &loopback_hosts));
        assert!(!host_header_is_allowed("[attacker.example]:1421", &loopback_hosts));
        assert!(!host_header_is_allowed("[fd7a::2]:1421", &loopback_hosts));

        let wildcard_hosts = build_allowed_hosts("[::]:1421", None, &[]);
        assert_eq!(wildcard_hosts, vec!["127.0.0.1", "localhost"]);
        assert!(!host_header_is_allowed("[::]:1421", &wildcard_hosts));
        assert!(!host_header_is_allowed("[fd7a::1]:1421", &wildcard_hosts));

        let explicit_hosts =
            build_allowed_hosts("0.0.0.0:1421", Some("[fd7a::1]"), &["::1".to_string()]);
        assert!(host_header_is_allowed("[::1]:1421", &explicit_hosts));
        assert!(host_header_is_allowed("[fd7a::1]:1421", &explicit_hosts));
        assert!(!host_header_is_allowed("[fd7a::2]:1421", &explicit_hosts));
        assert!(!host_header_is_allowed("[::1]:badport", &explicit_hosts));
    }

    #[test]
    fn json_response_applies_security_headers_once() {
        let resp = json_response(421, &json!({ "error": "Host não autorizado" }));
        let xfo_count = resp
            .headers()
            .iter()
            .filter(|h| h.field.as_str().as_str().eq_ignore_ascii_case("X-Frame-Options"))
            .count();
        let xcto_count = resp
            .headers()
            .iter()
            .filter(|h| {
                h.field
                    .as_str()
                    .as_str()
                    .eq_ignore_ascii_case("X-Content-Type-Options")
            })
            .count();
        assert_eq!(xfo_count, 1);
        assert_eq!(xcto_count, 1);
    }

    #[test]
    fn parse_quick_input_rejects_malformed_ignored_raws() {
        let store = Mutex::new(TaskStore::open_in_memory().unwrap());
        assert!(
            dispatch(
                &store,
                "parse_quick_input",
                &json!({ "text": "Comprar amanhã", "ignoredRaws": "amanhã" }),
            )
            .is_err()
        );
        assert!(
            dispatch(
                &store,
                "parse_quick_input",
                &json!({ "text": "Comprar amanhã", "ignoredRaws": [123] }),
            )
            .is_err()
        );
        let ok = dispatch(
            &store,
            "parse_quick_input",
            &json!({ "text": "Comprar amanhã", "ignoredRaws": null }),
        )
        .unwrap();
        assert!(ok["planned_date"].is_string());
    }
}
