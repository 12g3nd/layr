use std::{
    env,
    fs::File,
    io::{self, BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::Command,
    thread,
    time::Duration,
};

const ORIGIN: &str = "127.0.0.1:8090";
const FILES: &str = env!("LAYR_FILES");

fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("woff2") => "font/woff2",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn serve(mut socket: TcpStream, root: &Path) -> io::Result<()> {
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
    socket.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new(&socket);
    let mut request = String::new();
    // Read only a bounded request line. No endpoint accepts a request body.
    use std::io::Read;
    reader.by_ref().take(8192).read_line(&mut request)?;
    let mut words = request.split_ascii_whitespace();
    let method = words.next();
    let target = words.next().unwrap_or("").split('?').next().unwrap_or("");
    let path = match target.strip_prefix('/') {
        Some("") => "index.html",
        Some(path) => path,
        None => "",
    };
    if !matches!(method, Some("GET" | "HEAD")) || !FILES.lines().any(|file| file == path) {
        return socket.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    }
    let mut file = File::open(root.join(path))?;
    write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n", mime(path), file.metadata()?.len())?;
    if method == Some("GET") {
        io::copy(&mut file, &mut socket)?;
    }
    Ok(())
}

fn open_browser() {
    let url = format!("http://{ORIGIN}/");
    let browser = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = Command::new(browser).arg(url).spawn();
}

fn main() -> io::Result<()> {
    let listener = TcpListener::bind(ORIGIN)?;
    let executable = env::current_exe()?;
    let root = executable.parent().ok_or(io::ErrorKind::NotFound)?;
    println!("Layr is running at http://{ORIGIN}/. Close this window to stop serving.");
    if !env::args().any(|a| a == "--no-browser") {
        open_browser();
    }
    thread::scope(|pool| -> io::Result<()> {
        for _ in 0..4 {
            let listener = listener.try_clone()?;
            pool.spawn(move || {
                for socket in listener.incoming().flatten() {
                    let _ = serve(socket, root);
                }
            });
        }
        Ok(())
    })
}
