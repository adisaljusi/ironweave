//! A one-request loopback HTTP fixture. The test drives each write, including disconnects.
use std::{collections::BTreeMap, io, net::SocketAddr, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};

const HEADER_LIMIT: usize = 16 * 1024;
const BODY_LIMIT: usize = 1024 * 1024;

pub struct Loopback(TcpListener);

impl Loopback {
    pub async fn bind() -> io::Result<Self> {
        Ok(Self(
            TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?,
        ))
    }

    pub fn address(&self) -> io::Result<SocketAddr> {
        self.0.local_addr()
    }

    /// Accepts one request with a bounded Content-Length and a five-second deadline.
    pub async fn receive(&self) -> io::Result<Exchange> {
        timeout(Duration::from_secs(5), async {
            let (socket, _) = self.0.accept().await?;
            Exchange::read(socket).await
        })
        .await?
    }
}

pub struct Exchange {
    pub request_line: String,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
    socket: TcpStream,
}

impl Exchange {
    async fn read(mut socket: TcpStream) -> io::Result<Self> {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 2048];
        let end = loop {
            let n = socket.read(&mut chunk).await?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(i) = buf.windows(4).position(|b| b == b"\r\n\r\n") {
                if i > HEADER_LIMIT {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                break i;
            }
            if buf.len() > HEADER_LIMIT {
                return Err(io::ErrorKind::InvalidData.into());
            }
        };
        let header = std::str::from_utf8(&buf[..end]).map_err(|_| io::ErrorKind::InvalidData)?;
        let mut lines = header.split("\r\n");
        let request_line = lines.next().ok_or(io::ErrorKind::InvalidData)?.to_owned();
        let mut headers = BTreeMap::new();
        for line in lines {
            let (key, value) = line.split_once(':').ok_or(io::ErrorKind::InvalidData)?;
            headers.insert(key.to_ascii_lowercase(), value.trim().to_owned());
        }
        let length: usize = headers
            .get("content-length")
            .map_or("0", String::as_str)
            .parse()
            .map_err(|_| io::ErrorKind::InvalidData)?;
        let mut body = buf.split_off(end + 4);
        if length > BODY_LIMIT || body.len() > length {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let received = body.len();
        body.resize(length, 0);
        socket.read_exact(&mut body[received..]).await?;
        Ok(Self {
            request_line,
            headers,
            body,
            socket,
        })
    }

    /// Starts a close-delimited response, permitting immediate, caller-paced SSE writes.
    pub async fn start(&mut self, status: u16, content_type: &str) -> io::Result<()> {
        let header = format!(
            "HTTP/1.1 {status} Fixture\r\nContent-Type: {content_type}\r\nConnection: close\r\n\r\n"
        );
        self.write(header.as_bytes()).await
    }

    pub async fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        timeout(Duration::from_secs(5), self.socket.write_all(bytes)).await?
    }
}
