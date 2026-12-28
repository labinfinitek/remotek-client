//! Il terminale su Android: `portable-pty` non compila per Android (la sua
//! dipendenza `termios` 0.2 non lo conosce), quindi qui c'e' solo quello che
//! usa src/server/terminal_service.rs, con gli stessi nomi: li' il modulo si
//! importa al posto di `portable_pty`.
//!
//! La shell e' `/system/bin/sh`, che c'e' su ogni Android: al cliente non
//! serve installare altro. Gira come l'utente dell'app Remotek, dentro la
//! sandbox di Android: niente root e niente dati delle altre app.
//!
//! Si compila anche nei test su Linux, dove lo si prova.

use hbb_common::{
    anyhow::{self, bail},
    config::Config,
    libc, log,
};
use std::{
    io::{self, Read, Write},
    os::unix::{
        io::{AsRawFd, FromRawFd, OwnedFd},
        process::{CommandExt, ExitStatusExt},
    },
    path::PathBuf,
    process::Command,
    thread,
    time::Duration,
};

/// La shell di Android.
pub const SHELL: &str = "/system/bin/sh";

/// La cartella della shell e di exec, dentro i dati dell'app: la cartella di
/// partenza di un'app e' `/`, dove non si scrive.
pub fn casa() -> PathBuf {
    let c = Config::path("casa");
    match std::fs::create_dir_all(&c) {
        Ok(()) => c,
        Err(e) => {
            log::warn!("cartella del terminale non creata: {}", e);
            PathBuf::from("/")
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PtySize {
    pub rows: u16,
    pub cols: u16,
    pub pixel_width: u16,
    pub pixel_height: u16,
}

impl PtySize {
    fn winsize(self) -> libc::winsize {
        libc::winsize {
            ws_row: self.rows,
            ws_col: self.cols,
            ws_xpixel: self.pixel_width,
            ws_ypixel: self.pixel_height,
        }
    }
}

pub struct PtyPair {
    pub master: Master,
    pub slave: Slave,
}

pub struct Master(OwnedFd);
pub struct Slave(OwnedFd);

pub struct Sistema;

pub fn native_pty_system() -> Sistema {
    Sistema
}

impl Sistema {
    pub fn openpty(&self, size: PtySize) -> anyhow::Result<PtyPair> {
        let (mut master, mut slave) = (-1, -1);
        let mut size = size.winsize();
        let esito = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if esito != 0 {
            bail!("openpty: {}", io::Error::last_os_error());
        }
        let (master, slave) =
            unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        for fd in [&master, &slave] {
            if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
                bail!("fcntl: {}", io::Error::last_os_error());
            }
        }
        Ok(PtyPair {
            master: Master(master),
            slave: Slave(slave),
        })
    }
}

struct Lettore(std::fs::File);

impl Read for Lettore {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.0.read(buf) {
            // Il lato della shell e' chiuso: e' la fine dell'output.
            Err(e) if e.raw_os_error() == Some(libc::EIO) => Ok(0),
            altro => altro,
        }
    }
}

impl Master {
    pub fn resize(&self, size: PtySize) -> anyhow::Result<()> {
        let size = size.winsize();
        if unsafe { libc::ioctl(self.0.as_raw_fd(), libc::TIOCSWINSZ as _, &size) } != 0 {
            bail!("TIOCSWINSZ: {}", io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn try_clone_reader(&self) -> anyhow::Result<Box<dyn Read + Send>> {
        Ok(Box::new(Lettore(self.0.try_clone()?.into())))
    }

    pub fn take_writer(&self) -> anyhow::Result<Box<dyn Write + Send>> {
        Ok(Box::new(std::fs::File::from(self.0.try_clone()?)))
    }
}

pub struct CommandBuilder(Command);

impl CommandBuilder {
    pub fn new(programma: &str) -> Self {
        Self(Command::new(programma))
    }

    pub fn env(&mut self, chiave: &str, valore: impl AsRef<std::ffi::OsStr>) {
        self.0.env(chiave, valore);
    }

    pub fn cwd(&mut self, cartella: impl AsRef<std::path::Path>) {
        self.0.current_dir(cartella);
    }
}

impl Slave {
    pub fn spawn_command(
        &self,
        comando: CommandBuilder,
    ) -> anyhow::Result<Box<dyn Child + Send + Sync>> {
        let mut c = comando.0;
        c.stdin(self.0.try_clone()?)
            .stdout(self.0.try_clone()?)
            .stderr(self.0.try_clone()?);
        // Fra fork ed exec solo chiamate di sistema: l'app ha molti thread.
        unsafe { c.pre_exec(prepara_figlio) };
        Ok(Box::new(c.spawn()?))
    }
}

/// Nel figlio, prima di exec: segnali di default, sessione nuova col pty come
/// terminale di controllo, e nessun altro descrittore dell'app alla shell.
fn prepara_figlio() -> io::Result<()> {
    unsafe {
        for s in [
            libc::SIGCHLD,
            libc::SIGHUP,
            libc::SIGINT,
            libc::SIGQUIT,
            libc::SIGTERM,
            libc::SIGALRM,
        ] {
            libc::signal(s, libc::SIG_DFL);
        }
        if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
            return Err(io::Error::last_os_error());
        }
        let massimo = match libc::sysconf(libc::_SC_OPEN_MAX) {
            n if n > 0 && n < 65536 => n as i32,
            _ => 65536,
        };
        for fd in 3..massimo {
            // Un descrittore chiuso da' errore, e va bene.
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
    }
    Ok(())
}

/// Lo stato d'uscita, col nome del metodo di `portable-pty`; ucciso da un
/// segnale: 128 + il segnale, come exec (src/remotek/exec.rs).
pub struct ExitStatus(std::process::ExitStatus);

impl ExitStatus {
    pub fn exit_code(&self) -> u32 {
        match (self.0.code(), self.0.signal()) {
            (Some(c), _) => c as u32,
            (None, Some(s)) => 128 + s as u32,
            (None, None) => 1,
        }
    }
}

pub trait Child: std::fmt::Debug {
    fn process_id(&self) -> Option<u32>;
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>>;
    /// Avvisa la shell (SIGHUP) e, se non esce, la uccide col suo gruppo.
    fn kill(&mut self) -> io::Result<()>;
}

impl Child for std::process::Child {
    fn process_id(&self) -> Option<u32> {
        Some(self.id())
    }

    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        Ok(std::process::Child::try_wait(self)?.map(ExitStatus))
    }

    fn kill(&mut self) -> io::Result<()> {
        // Gia' raccolto: il numero del gruppo potrebbe essere di un altro.
        if std::process::Child::try_wait(self)?.is_some() {
            return Ok(());
        }
        // `setsid` in `prepara_figlio`: il gruppo ha il numero della shell.
        let gruppo = self.id() as i32;
        unsafe { libc::killpg(gruppo, libc::SIGHUP) };
        for _ in 0..5 {
            thread::sleep(Duration::from_millis(50));
            if std::process::Child::try_wait(self)?.is_some() {
                return Ok(());
            }
        }
        unsafe { libc::killpg(gruppo, libc::SIGKILL) };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    const MISURA: PtySize = PtySize {
        rows: 31,
        cols: 97,
        pixel_width: 0,
        pixel_height: 0,
    };

    fn apri() -> (PtyPair, Box<dyn Child + Send + Sync>) {
        let p = native_pty_system().openpty(MISURA).unwrap();
        let mut c = CommandBuilder::new("/bin/sh");
        c.env("PROVA", "valore");
        c.cwd("/");
        let figlio = p.slave.spawn_command(c).unwrap();
        (p, figlio)
    }

    fn aspetta(figlio: &mut Box<dyn Child + Send + Sync>) -> u32 {
        let inizio = Instant::now();
        loop {
            if let Some(s) = figlio.try_wait().unwrap() {
                return s.exit_code();
            }
            assert!(inizio.elapsed() < Duration::from_secs(10), "non esce");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn la_shell_ha_il_terminale_la_misura_e_il_codice() {
        let (p, mut figlio) = apri();
        let mut lettore = p.master.try_clone_reader().unwrap();
        let mut scrittore = p.master.take_writer().unwrap();
        // `/dev/tty` si apre solo col terminale di controllo.
        scrittore
            .write_all(b"stty size </dev/tty; echo $PROVA-$PWD; ls /proc/self/fd | wc -l; exit 7\n")
            .unwrap();
        assert_eq!(aspetta(&mut figlio), 7);
        drop(p);
        drop(scrittore);
        let mut testo = String::new();
        lettore.read_to_string(&mut testo).unwrap();
        assert!(testo.contains("31 97"), "{testo}");
        assert!(testo.contains("valore-/"), "{testo}");
        // 0, 1, 2 e la cartella che `ls` legge.
        assert!(testo.contains("\n4\r\n"), "{testo}");
    }

    #[test]
    fn kill_chiude_anche_una_shell_che_ignora_sighup() {
        let (p, mut figlio) = apri();
        let mut lettore = p.master.try_clone_reader().unwrap();
        let mut scrittore = p.master.take_writer().unwrap();
        scrittore
            .write_all(b"trap '' HUP; echo pron''to; while :; do sleep 1; done\n")
            .unwrap();
        let (mut testo, mut buf) = (Vec::new(), [0u8; 256]);
        while !String::from_utf8_lossy(&testo).contains("pronto") {
            let n = lettore.read(&mut buf).unwrap();
            testo.extend_from_slice(&buf[..n]);
        }
        figlio.kill().unwrap();
        assert_eq!(aspetta(&mut figlio), 128 + libc::SIGKILL as u32);
        figlio.kill().unwrap();
    }

    #[test]
    fn una_misura_nuova_arriva_alla_shell() {
        let (p, mut figlio) = apri();
        let mut lettore = p.master.try_clone_reader().unwrap();
        p.master
            .resize(PtySize {
                rows: 12,
                cols: 34,
                ..MISURA
            })
            .unwrap();
        p.master
            .take_writer()
            .unwrap()
            .write_all(b"stty size; exit\n")
            .unwrap();
        aspetta(&mut figlio);
        drop(p);
        let mut testo = String::new();
        lettore.read_to_string(&mut testo).unwrap();
        assert!(testo.contains("12 34"), "{testo}");
    }
}
