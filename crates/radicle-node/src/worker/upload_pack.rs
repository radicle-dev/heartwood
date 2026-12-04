use std::io;
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use fetch::{ByteSlice as _, RemoteProgress};

use radicle::Storage;
use radicle::identity::RepoId;
use radicle::node::events;
use radicle::node::events::Emitter;
use radicle::node::{Event, NodeId};
use radicle::storage::git::paths;

use crate::runtime::id_suffix;

/// Perform the Git upload-pack process, given that the Git request
/// `header` has already been read and parsed.
///
/// N.b. The upload-pack process itself is strict, i.e. it will read
/// requests from the client indefinitely, and so the client side MUST
/// send the EOF file message.
pub fn upload_pack<R, W>(
    rid: &RepoId,
    remote: NodeId,
    storage: &Storage,
    emitter: &Emitter<Event>,
    mut recv: R,
    send: W,
    timeout: Duration,
) -> io::Result<ExitStatus>
where
    R: io::Read + Send,
    W: io::Write + Send,
{
    let timer = Instant::now();
    let git_dir = paths::repository(storage, rid);
    let mut child = {
        let mut cmd = Command::new("git");

        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(
            &mut cmd,
            radicle_windows::process::creation_flags::CREATE_NO_WINDOW.0,
        );

        cmd.current_dir(git_dir)
            .env_clear()
            .envs(std::env::vars().filter(|(key, _)| key == "PATH" || key.starts_with("GIT_TRACE")))
            .env("GIT_PROTOCOL", "version=2")
            .args([
                "-c",
                "uploadpack.allowAnySha1InWant=true",
                "-c",
                "uploadpack.allowRefInWant=true",
                "-c",
                "lsrefs.unborn=ignore",
                "upload-pack",
                "--strict",
                format!("--timeout={}", timeout.as_secs()).as_str(),
                ".",
            ])
            .stdout(Stdio::piped())
            .stdin(Stdio::piped())
            .stderr(Stdio::inherit());

        cmd.spawn()?
    };

    #[cfg(windows)]
    let job = radicle_windows::jobs::Job::for_child(&child)?;

    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = io::BufReader::new(child.stdout.take().unwrap());
    let mut reporter = Reporter::new(*rid, remote, emitter.clone(), send);

    thread::scope(|s| {
        thread::Builder::new()
            .name(upload_pack_thread_name("w", &remote, rid))
            .spawn_scoped(s, || {
                if let Err(e) = io::copy(&mut stdout, &mut reporter) {
                    log::debug!(target: "worker", "Failure on upload-pack writer for {}: {e}", rid);
                    emitter.emit(events::UploadPack::error(*rid, remote, e).into());
                }
            })?;

        let reader = thread::Builder::new()
            .name(upload_pack_thread_name("r", &remote, rid))
            .spawn_scoped(s, || {
                if let Err(e) = io::copy(&mut recv, &mut stdin) {
                    log::debug!(target: "worker", "Failure on upload-pack reader for {}: {e}", rid);
                    emitter.emit(events::UploadPack::error(*rid, remote, e).into());
                }
            })?;

        // N.b. we only care if the `reader` is finished. We then kill
        // the child which will end the thread for the sender.
        if let Err(e) = reader.join() {
            log::warn!(target: "worker", "Upload pack thread panicked: {e:?}");
        }

        #[cfg(unix)]
        return child.kill();

        #[cfg(windows)]
        return job.terminate(3);
    })?;

    let status = child.wait()?;
    emitter.emit(events::UploadPack::done(*rid, remote, status).into());
    log::debug!(target: "worker", "Upload pack finished ({}ms)", timer.elapsed().as_millis());
    Ok(status)
}

/// A combination of the upload-pack sender with an [`Emitter`] for reporting
/// the progress events to subscribers.
struct Reporter<W> {
    rid: RepoId,
    remote: NodeId,
    emitter: Emitter<Event>,
    send: W,
    total: usize,
}

impl<W> Reporter<W> {
    fn new(rid: RepoId, remote: NodeId, emitter: Emitter<Event>, send: W) -> Self {
        Self {
            rid,
            remote,
            emitter,
            send,
            total: 0,
        }
    }

    fn emit(&mut self, buf: &[u8]) {
        let event = match Self::as_upload_pack_progress(buf) {
            Some(progress) => events::UploadPack::write(self.rid, self.remote, progress),
            None => {
                self.total += buf.len();
                events::UploadPack::pack_progress(self.rid, self.remote, self.total)
            }
        };
        log::trace!(target: "worker", "upload-pack progress: {event:?}");
        self.emitter.emit(event.into());
    }

    fn as_upload_pack_progress(buf: &[u8]) -> Option<events::upload_pack::Progress> {
        use events::upload_pack::Progress::*;
        let RemoteProgress {
            action, step, max, ..
        } = RemoteProgress::from_bytes(buf)?;
        if action.contains_str("Counting objects") {
            step.and_then(|processed| max.map(|total| Counting { processed, total }))
        } else if action.contains_str("Compressing objects") {
            step.and_then(|processed| max.map(|total| Compressing { processed, total }))
        } else if action.contains_str("Enumerating objects") {
            max.map(|total| Enumerating { total })
        } else {
            None
        }
    }
}

impl<W> io::Write for Reporter<W>
where
    W: io::Write,
{
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.send.write(buf)?;
        self.emit(buf);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.send.flush()
    }
}

/// The Git request packet-line for a repository.
///
/// See <https://git-scm.com/docs/pack-protocol.html#_git_transport>.
///
/// Example: `0032git-upload-pack /rad:z3gqcJUoA1n9HaHKufZs5FCSGazv5.git\0host=myserver.com\0`
#[derive(Debug)]
pub struct GitRequest {
    pub repo: RepoId,
    #[allow(dead_code)]
    pub path: String,
    #[allow(dead_code)]
    pub host: Option<(String, Option<u16>)>,
    pub extra: Vec<(String, Option<String>)>,
}

impl GitRequest {
    pub(super) fn from_packetline(
        packet_line: gix_packetline::PacketLineRef<'_>,
    ) -> Option<GitRequest> {
        packet_line.as_slice().and_then(Self::parse)
    }

    /// Parse a Git command from a packet-line.
    fn parse(input: &[u8]) -> Option<Self> {
        let input = std::str::from_utf8(input).ok()?;
        let mut parts = input
            .strip_prefix("git-upload-pack ")?
            .split_terminator('\0');

        let path = parts.next()?.to_owned();
        let repo = path.strip_prefix('/')?.parse().ok()?;
        let host = match parts.next() {
            None | Some("") => None,
            Some(host) => {
                let host = host.strip_prefix("host=")?;
                match host.split_once(':') {
                    None => Some((host.to_owned(), None)),
                    Some((host, port)) => {
                        let port = port.parse::<u16>().ok()?;
                        Some((host.to_owned(), Some(port)))
                    }
                }
            }
        };
        let extra = parts
            .skip_while(|part| part.is_empty())
            .map(|part| match part.split_once('=') {
                None => (part.to_owned(), None),
                Some((k, v)) => (k.to_owned(), Some(v.to_owned())),
            })
            .collect();

        Some(Self {
            repo,
            path,
            host,
            extra,
        })
    }
}

/// Short enough for the 15 bytes Linux keeps of a thread name.
fn upload_pack_thread_name(direction: &str, remote: &NodeId, rid: &RepoId) -> String {
    format!("{direction}-{}-{}", id_suffix(remote, 6), id_suffix(rid, 5))
}

#[cfg(test)]
mod tests {
    use std::str::FromStr as _;

    use super::*;

    #[test]
    fn thread_name_fits_linux_and_identifies_the_transfer() {
        let remote = NodeId::from_str("z6MkiswaKJ85vafhffCGBu2gdBsYoDAyHVBWRxL3j297fwS9").unwrap();
        let rid = RepoId::from_str("rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji").unwrap();
        let name = upload_pack_thread_name("w", &remote, &rid);

        assert_eq!(name, "w-97fwS9-CL7ji");
        assert!(name.len() <= 15);
    }
}
