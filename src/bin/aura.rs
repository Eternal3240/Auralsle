//! `aura.exe` — 灵屿 AuraIsle 伴生命令行程序（1:1 对标 `BrimDeck.Notify/Program.cs`）。
//!
//! 子命令：
//! - `aura hook <format> [--name <tool>] [--id <id>]`   从 stdin 读 hook JSON，经命名管道连接灵屿并按需输出决策 JSON
//! - `aura agent report --tool <n> --session <s> --state <st> [...]`   脚本主动上报 Agent 会话状态
//! - `aura notify send <title> [-b body] [-s source] [--action KEY=LABEL] [--timeout 5m]`   发送可交互通知（退出码 0=按钮 4=关闭 5=超时）
//! - `aura notify close <replace_id>`   关闭指定 replace_id 通知
//! - `aura --stdio`   帧协议标准输入/输出透传

use auralsle::agent::pipe::connect_client;
use auralsle::agent::protocol::{
    agent_states, exchange_frame, hook_formats, msg_type, plan_hook, quiet_for, read_frame,
    wait_result, write_frame, MAX_TIMEOUT_MS, NoticeActionInfo, NoticeMessage,
};
use auralsle::agent::transcripts::{
    call_has_result_in_lines, file_length, is_interrupted_record, TranscriptTail, INTERRUPT_MARK,
};
use serde_json::Value;
use std::env;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_help();
        std::process::exit(0);
    }
    if matches!(args[0].as_str(), "-v" | "--version" | "version") {
        println!("aura {}", env!("CARGO_PKG_VERSION"));
        std::process::exit(0);
    }

    let code = match args[0].as_str() {
        "--stdio" => cmd_stdio(),
        "hook" => cmd_hook(&args[1..]),
        "agent" => cmd_agent(&args[1..]),
        "notify" => cmd_notify(&args[1..]),
        other => {
            eprintln!("aura: 未知子命令 '{other}'，运行 'aura --help' 查看用法");
            2
        }
    };
    std::process::exit(code);
}

fn print_help() {
    println!(
        "aura {} — 灵屿 AuraIsle Agent Hook 与通知命令行\n\n\
        用法:\n  \
          aura hook <format> [--name <tool>] [--id <id>]\n  \
          aura agent report --tool <name> [--id <id>] --session <id> --state <state> [--project <p>] [--title <t>] [--message <m>] [--transcript <path>]\n  \
          aura notify send <title> [-b|--body <body>] [-s|--source <name>] [--action KEY=LABEL]... [--timeout 5m] [-k|--replace <key>] [--level flash|stay|plain]\n  \
          aura notify close <replace_id>\n  \
          aura --stdio\n",
        env!("CARGO_PKG_VERSION")
    );
}

fn cmd_stdio() -> i32 {
    let mut pipe = match connect_client(None, 500) {
        Ok(p) => p,
        Err(_) => return 1,
    };
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    while let Ok(Some(msg)) = read_frame(&mut stdin) {
        let waiting = msg.wait == Some(true);
        if write_frame(&mut pipe, &msg).is_err() {
            return 1;
        }
        match read_frame(&mut pipe) {
            Ok(Some(reply)) => {
                if write_frame(&mut stdout, &reply).is_err() {
                    return 1;
                }
                if waiting && reply.waiting == Some(true) {
                    if let Ok(Some(res)) = read_frame(&mut pipe) {
                        let _ = write_frame(&mut stdout, &res);
                    }
                    break;
                }
            }
            _ => return 1,
        }
    }
    0
}

fn cmd_hook(args: &[String]) -> i32 {
    if args.is_empty() {
        return 0;
    }
    let format = args[0].as_str();
    let mut name: Option<String> = None;
    let mut id: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--name" if i + 1 < args.len() => {
                name = Some(args[i + 1].clone());
                i += 2;
            }
            "--id" if i + 1 < args.len() => {
                id = Some(args[i + 1].clone());
                i += 2;
            }
            _ => i += 1,
        }
    }

    let tool_id = id.unwrap_or_else(|| format.to_string());
    let tool_name = name.unwrap_or_else(|| hook_formats::default_name(format).to_string());

    let mut raw = String::new();
    let _ = io::stdin().read_to_string(&mut raw);
    let val: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => {
            if let Some(q) = quiet_for(format, "") {
                println!("{q}");
            }
            return 0;
        }
    };

    let plan = plan_hook(format, &tool_id, &tool_name, &val);
    let mut pipe = match connect_client(None, 250) {
        Ok(p) => p,
        Err(_) => {
            // 灵屿未运行时静默退出 0，绝不阻断用户的 AI 编码工具
            if let Some(q) = plan.quiet {
                println!("{q}");
            }
            return 0;
        }
    };

    if let Some(ref rep) = plan.report {
        let _ = exchange_frame(&mut pipe, rep);
    }
    if let Some(ref notice) = plan.notice {
        let _ = exchange_frame(&mut pipe, notice);
    }

    if let Some(mut ask) = plan.ask.clone() {
        ask.timeout_ms.get_or_insert(MAX_TIMEOUT_MS);
        let reply = match exchange_frame(&mut pipe, &ask) {
            Ok(r) => r,
            Err(_) => {
                if let Some(q) = plan.quiet {
                    println!("{q}");
                }
                return 0;
            }
        };

        if reply.waiting == Some(true) {
            let done_flag = Arc::new(AtomicBool::new(false));
            if let Some(watch) = plan.watch.as_ref() {
                let f = watch.file.clone();
                let tool = watch.tool.clone();
                let call = watch.call.clone();
                let moved_msg = watch.moved.clone();
                let int_msg = watch.interrupted.clone();
                let df = Arc::clone(&done_flag);
                let _ = std::thread::spawn(move || {
                    let Some(init_len) = file_length(&f) else {
                        return;
                    };
                    let mut tail = TranscriptTail::new(f, init_len);
                    while !df.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(500));
                        if df.load(Ordering::Relaxed) {
                            break;
                        }
                        let lines = tail.read_new_lines();
                        if lines.is_empty() {
                            continue;
                        }
                        let interrupted = lines.iter().any(|l| {
                            l.contains(INTERRUPT_MARK)
                                && serde_json::from_str::<Value>(l)
                                    .ok()
                                    .is_some_and(|v| is_interrupted_record(&v))
                        });
                        if interrupted {
                            if let Ok(mut p) = connect_client(None, 200) {
                                let _ = exchange_frame(&mut p, &int_msg);
                            }
                            std::process::exit(0);
                        }
                        if call_has_result_in_lines(&lines, &tool, &call) {
                            if let Ok(mut p) = connect_client(None, 200) {
                                let _ = exchange_frame(&mut p, &moved_msg);
                            }
                            std::process::exit(0);
                        }
                    }
                });
            }

            let wait_res = read_frame(&mut pipe);
            done_flag.store(true, Ordering::Relaxed);
            if let Ok(Some(res)) = wait_res {
                if res.result.as_deref() == Some(wait_result::ACTION) {
                    if let Some(out) = plan.build_stdout_reply(Some(&res)) {
                        println!("{out}");
                        let _ = io::stdout().flush();
                        if let Some(ref answered) = plan.answered {
                            if let Ok(mut p2) = connect_client(None, 200) {
                                let _ = exchange_frame(&mut p2, answered);
                            }
                        }
                    }
                }
            }
            return 0;
        }
    }

    if let Some(q) = plan.quiet {
        println!("{q}");
    }
    0
}

fn cmd_agent(args: &[String]) -> i32 {
    if args.is_empty() || args[0] != "report" {
        eprintln!("aura agent: 仅支持 'report'");
        return 2;
    }
    let mut tool = String::new();
    let mut id = String::new();
    let mut session = String::new();
    let mut state = String::new();
    let mut project = None;
    let mut title = None;
    let mut message = None;
    let mut transcript = None;

    let mut i = 1;
    while i < args.len() {
        let next = args.get(i + 1).cloned();
        match (args[i].as_str(), next) {
            ("--tool", Some(v)) => {
                tool = v;
                i += 2;
            }
            ("--id", Some(v)) => {
                id = v;
                i += 2;
            }
            ("--session", Some(v)) => {
                session = v;
                i += 2;
            }
            ("--state", Some(v)) => {
                state = v;
                i += 2;
            }
            ("--project", Some(v)) => {
                project = Some(v);
                i += 2;
            }
            ("--title", Some(v)) => {
                title = Some(v);
                i += 2;
            }
            ("--message", Some(v)) => {
                message = Some(v);
                i += 2;
            }
            ("--transcript", Some(v)) => {
                transcript = Some(v);
                i += 2;
            }
            _ => i += 1,
        }
    }

    if tool.trim().is_empty() || session.trim().is_empty() || !agent_states::is_valid(&state) {
        eprintln!("aura agent report: 需要有效的 --tool、--session 与 --state");
        return 2;
    }
    let app_id = if id.trim().is_empty() {
        tool.to_ascii_lowercase().replace(' ', "-")
    } else {
        id
    };
    let msg = NoticeMessage {
        msg_type: msg_type::AGENT.into(),
        app_id: Some(app_id),
        app_name: Some(tool),
        session: Some(session),
        state: Some(state),
        context: project,
        title,
        body: message,
        transcript,
        ..Default::default()
    };
    let Ok(mut pipe) = connect_client(None, 500) else {
        return 0;
    };
    if exchange_frame(&mut pipe, &msg).is_ok() {
        0
    } else {
        1
    }
}

fn cmd_notify(args: &[String]) -> i32 {
    if args.is_empty() {
        eprintln!("aura notify: 需要子命令 send 或 close");
        return 2;
    }
    match args[0].as_str() {
        "close" => {
            let Some(key) = args.get(1) else {
                eprintln!("aura notify close <replace_id>");
                return 2;
            };
            let Ok(mut pipe) = connect_client(None, 500) else {
                return 0;
            };
            let msg = NoticeMessage {
                msg_type: msg_type::CLOSE.into(),
                replace_id: Some(key.clone()),
                ..Default::default()
            };
            let _ = exchange_frame(&mut pipe, &msg);
            0
        }
        "send" => cmd_notify_send(&args[1..]),
        other => {
            eprintln!("aura notify: 未知子命令 '{other}'");
            2
        }
    }
}

fn cmd_notify_send(args: &[String]) -> i32 {
    let mut title: Option<String> = None;
    let mut body: Option<String> = None;
    let mut source: Option<String> = None;
    let mut replace_id: Option<String> = None;
    let mut level: Option<String> = None;
    let mut actions: Vec<NoticeActionInfo> = Vec::new();
    let mut timeout_ms: i64 = 5 * 60 * 1000;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if let Some(src) = a.strip_prefix("--source=") {
            source = Some(src.to_string());
            i += 1;
            continue;
        }
        match a {
            "-b" | "--body" if i + 1 < args.len() => {
                body = Some(args[i + 1].clone());
                i += 2;
            }
            "-s" | "--source" if i + 1 < args.len() => {
                source = Some(args[i + 1].clone());
                i += 2;
            }
            "-k" | "--replace" if i + 1 < args.len() => {
                replace_id = Some(args[i + 1].clone());
                i += 2;
            }
            "--level" if i + 1 < args.len() => {
                level = Some(args[i + 1].clone());
                i += 2;
            }
            "--action" if i + 1 < args.len() => {
                let raw = &args[i + 1];
                if let Some((k, l)) = raw.split_once('=') {
                    actions.push(NoticeActionInfo {
                        key: k.to_string(),
                        label: l.to_string(),
                        style: actions.is_empty().then(|| "primary".to_string()),
                        ..Default::default()
                    });
                }
                i += 2;
            }
            "--timeout" if i + 1 < args.len() => {
                timeout_ms = parse_timeout_ms(&args[i + 1]).unwrap_or(5 * 60 * 1000);
                i += 2;
            }
            _ if !a.starts_with('-') && title.is_none() => {
                title = Some(a.to_string());
                i += 1;
            }
            _ => i += 1,
        }
    }

    let Some(title) = title else {
        eprintln!("aura notify send: 缺少标题");
        return 2;
    };
    let wait = !actions.is_empty();
    let app_name = source.unwrap_or_else(|| "CLI".into());
    let msg = NoticeMessage {
        msg_type: msg_type::NOTIFY.into(),
        app_id: Some(app_name.to_ascii_lowercase().replace(' ', "-")),
        app_name: Some(app_name),
        title: Some(title),
        body,
        replace_id,
        level,
        actions: (!actions.is_empty()).then_some(actions),
        wait: wait.then_some(true),
        timeout_ms: wait.then_some(timeout_ms.clamp(1000, MAX_TIMEOUT_MS)),
        ..Default::default()
    };

    let Ok(mut pipe) = connect_client(None, 500) else {
        eprintln!("aura notify: 灵屿 AuraIsle 未运行");
        return 1;
    };
    let Ok(reply) = exchange_frame(&mut pipe, &msg) else {
        return 1;
    };
    if !wait || reply.waiting != Some(true) {
        return 0;
    }
    match read_frame(&mut pipe) {
        Ok(Some(res)) => match res.result.as_deref() {
            Some(wait_result::ACTION) => {
                if let Some(k) = res.action_key {
                    println!("{k}");
                }
                0
            }
            Some(wait_result::DISMISSED | wait_result::REPLACED) => 4,
            Some(wait_result::EXPIRED) => 5,
            _ => 4,
        },
        _ => 4,
    }
}

fn parse_timeout_ms(raw: &str) -> Option<i64> {
    let s = raw.trim().to_ascii_lowercase();
    if let Some(m) = s.strip_suffix('m') {
        return m.parse::<i64>().ok().map(|n| n * 60 * 1000);
    }
    if let Some(sec) = s.strip_suffix('s') {
        return sec.parse::<i64>().ok().map(|n| n * 1000);
    }
    s.parse::<i64>().ok().map(|n| n * 1000)
}
