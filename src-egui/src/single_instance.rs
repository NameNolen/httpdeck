//! 单实例运行：重复双击 exe 时只唤醒已有窗口，不再启动新进程。
//!
//! 通过本机回环端口通信：
//! - 首个实例启动后监听端口，收到 `show` 就恢复窗口并回 `httpdeck` 确认；
//! - 后启动的实例发出 `show`，收到确认后直接退出。

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

/// 实例间通信端口（仅本机回环；MCP 默认端口为 18787，这里避开）
const PORT: u16 = 18788;
const REQUEST: &[u8; 4] = b"show";
const REPLY: &[u8; 8] = b"httpdeck";

/// 已有实例在运行则请求它显示窗口，返回 true 表示本次启动应直接退出
pub fn wake_existing() -> bool {
    wake(PORT)
}

/// 命令行参数带 `--new`：强制再开一个独立实例，不参与单实例检查
pub fn force_new() -> bool {
    has_new_flag(std::env::args().skip(1))
}

fn has_new_flag(args: impl Iterator<Item = String>) -> bool {
    args.into_iter().any(|arg| arg == "--new")
}

/// 作为首个实例监听后续启动请求；端口被其它程序占用时返回 None
pub fn listen() -> Option<TcpListener> {
    TcpListener::bind(("127.0.0.1", PORT)).ok()
}

/// 在后台线程处理后续实例发来的「显示窗口」请求
pub fn serve(listener: TcpListener, ctx: &egui::Context) {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            handle(stream, &ctx);
        }
    });
}

fn wake(port: u16) -> bool {
    let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    if stream.write_all(REQUEST).is_err() {
        return false;
    }
    // 只有对端确认是 HttpDeck 才退出，避免误判其它程序占用的端口
    let mut reply = [0u8; 8];
    matches!(stream.read(&mut reply), Ok(n) if &reply[..n] == REPLY)
}

fn handle(mut stream: TcpStream, ctx: &egui::Context) {
    let mut buf = [0u8; 4];
    if stream.read_exact(&mut buf).is_err() || &buf != REQUEST {
        return;
    }
    crate::tray::show_main_window(ctx);
    let _ = stream.write_all(REPLY);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 没有实例监听时不应误判为已运行
    #[test]
    fn wake_without_listener_returns_false() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        assert!(!wake(port));
    }

    /// 收到 show 后回确认，启动方据此退出
    #[test]
    fn wake_detects_running_instance() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4];
            stream.read_exact(&mut buf).unwrap();
            assert_eq!(&buf, REQUEST);
            stream.write_all(REPLY).unwrap();
        });
        assert!(wake(port));
        server.join().unwrap();
    }

    /// 端口被非 HttpDeck 程序占用时不能退出
    #[test]
    fn wake_ignores_other_service() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4];
            let _ = stream.read_exact(&mut buf);
            let _ = stream.write_all(b"other");
        });
        assert!(!wake(port));
        server.join().unwrap();
    }

    /// 只有精确的 `--new` 才强制多开
    #[test]
    fn new_flag_is_detected() {
        assert!(has_new_flag(["--new".to_string()].into_iter()));
        assert!(has_new_flag(
            ["D:/work/api".to_string(), "--new".to_string()].into_iter()
        ));
        assert!(!has_new_flag(["--news".to_string()].into_iter()));
        assert!(!has_new_flag(Vec::<String>::new().into_iter()));
    }
}