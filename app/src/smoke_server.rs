use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

pub fn start() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind smoke provider");
    let address = listener.local_addr().expect("read smoke provider address");
    thread::spawn(move || loop {
        let Ok((mut stream, _)) = listener.accept() else {
            break;
        };
        let Some(request) = read_request(&mut stream) else {
            continue;
        };
        let request_line = request.lines().next().unwrap_or_default();
        let (status, content_type, body) = if request_line.starts_with("GET /v1/models ") {
            (
                "200 OK",
                "application/json",
                r#"{"data":[{"id":"smoke-model"}]}"#,
            )
        } else if request_line.starts_with("POST /v1/chat/completions ") {
            (
                "200 OK",
                "text/event-stream",
                concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Smoke response\"},\"finish_reason\":null}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: [DONE]\n\n"
                ),
            )
        } else {
            ("404 Not Found", "text/plain", "not found")
        };
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes());
    });
    format!("http://{address}/v1")
}

fn read_request(stream: &mut TcpStream) -> Option<String> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut request = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        let bytes_read = stream.read(&mut chunk).ok()?;
        if bytes_read == 0 {
            return None;
        }
        request.extend_from_slice(&chunk[..bytes_read]);
        let Some(header_end) = request.windows(4).position(|window| window == b"\r\n\r\n") else {
            continue;
        };
        let headers = String::from_utf8_lossy(&request[..header_end]);
        let content_length = headers
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find_map(|(name, value)| {
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())
                    .flatten()
            })
            .unwrap_or_default();
        if request.len() >= header_end + 4 + content_length {
            return Some(String::from_utf8_lossy(&request).into_owned());
        }
    }
}
