//! Il lato del pilota di `schermo` (solo Unix): l'elenco `--ammessi`, il
//! socket, il registro e i comandi. Una riga JSON per richiesta, una per
//! risposta, sempre con `"ok"`.

use super::super::terminale::{con_sessione, Evento};
use super::elenco::{Elenchi, Elenco, Spazio, ATTESA_ELENCO};
use super::{
    al_vero, misure_ridotte, rettangolo_al_vero, scala, zona_cambiata, Attesa, Esito, Fotogramma,
    Occhi, OGNI_MINIATURA,
};
use crate::client::{Data, Interface, KEY_MAP};
use crate::common::input::{
    MOUSE_BUTTON_LEFT, MOUSE_BUTTON_RIGHT, MOUSE_TYPE_DOWN, MOUSE_TYPE_MOVE, MOUSE_TYPE_UP,
    MOUSE_TYPE_WHEEL,
};
use crate::remotek::elementi;
use crate::ui_session_interface::Session;
use hbb_common::{
    config::{keys::OPTION_ALLOW_AUTO_RECORD_OUTGOING, LocalConfig},
    libc, tokio,
};
use image::{codecs::png::PngEncoder, ImageEncoder, RgbImage};
use serde_derive::Deserialize;
use serde_json::{json, Value};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::{Duration, Instant};

/// La riga piu' lunga che il pilota puo' mandare.
pub(in crate::remotek::cli) const MASSIMO_RIGA: usize = 64 * 1024;
/// Uscita quando la sessione era su ed e' caduta (il cliente o il PC l'ha
/// chiusa, la rete): il CLI non si ricollega.
pub(in crate::remotek::cli) const USCITA_CADUTA: i32 = 3;
/// Uscita quando il PC chiude la sessione alla fine della durata del
/// lasciapassare di schermo (`remotek::schermo::MOTIVO_DURATA`).
pub(in crate::remotek::cli) const USCITA_DURATA: i32 = 4;
/// Il file JSON lines del registro, nella cartella `--registro`.
const RIGHE_DEL_REGISTRO: &str = "registro.jsonl";
/// Le mosse intermedie di un trascinamento, e la pausa fra l'una e l'altra.
const PASSI_TRASCINA: i32 = 10;
const PAUSA_TRASCINA: Duration = Duration::from_millis(15);
/// I passi di rotella di un'azione, al massimo.
const MASSIMO_PASSI_ROTELLA: u32 = 50;
/// Ogni quanto il custode guarda il conto della pausa e manda la chat.
const PASSO_CUSTODE: Duration = Duration::from_millis(100);
const TESTO_PAUSA: &str = "una persona ha mosso il mouse del PC: manda riprendi";
const TESTO_FERMO: &str = "la persona al PC ha fermato l'agente: aspetta che scriva continua";
const TESTO_BLOCCATO: &str =
    "il PC scarta mouse e tastiera (schermata di blocco, accesso o UAC): aspetta che torni libero";

/// L'ID e' in una riga dell'elenco (righe vuote e `#` ignorate).
pub(in crate::remotek::cli) fn ammesso(elenco: &str, id: &str) -> bool {
    elenco
        .lines()
        .map(str::trim)
        .filter(|r| !r.is_empty() && !r.starts_with('#'))
        .any(|r| r == id)
}

fn utente() -> u32 {
    // Non fallisce mai (POSIX).
    unsafe { libc::geteuid() }
}

/// Toglie il socket quando il CLI esce.
struct SocketDaTogliere(PathBuf);

impl Drop for SocketDaTogliere {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_file(&self.0) {
            eprintln!("remotek-cli: socket {} non tolto: {e}", self.0.display());
        }
    }
}

/// Il socket al percorso dato, 0600, in una cartella dell'utente che gli
/// altri non possono scrivere; rifiutato se il percorso esiste.
pub(in crate::remotek::cli) fn crea_socket(percorso: &Path) -> Result<UnixListener, String> {
    let nome = percorso.display();
    if percorso.symlink_metadata().is_ok() {
        return Err(format!("il socket {nome} esiste gia'"));
    }
    let cartella = match percorso.parent() {
        Some(c) if !c.as_os_str().is_empty() => c,
        _ => Path::new("."),
    };
    let m = fs::metadata(cartella).map_err(|e| format!("cartella del socket: {e}"))?;
    if !m.is_dir() || m.uid() != utente() || m.mode() & 0o022 != 0 {
        return Err(format!(
            "la cartella del socket {nome} non e' dell'utente o e' scrivibile da altri"
        ));
    }
    // Il socket nasce gia' 0600: nessuno spiraglio prima di `set_permissions`.
    let prima = unsafe { libc::umask(0o177) };
    let ascolto = UnixListener::bind(percorso);
    unsafe { libc::umask(prima) };
    let ascolto = ascolto.map_err(|e| format!("socket {nome}: {e}"))?;
    if let Err(e) = fs::set_permissions(percorso, fs::Permissions::from_mode(0o600)) {
        // Si esce comunque con l'errore di `set_permissions`: se anche
        // questo fallisce, il percorso esistente fa rifiutare il prossimo avvio.
        fs::remove_file(percorso).ok();
        return Err(format!("socket {nome}: {e}"));
    }
    Ok(ascolto)
}

/// Le immagini consegnate e una riga JSON per comando e per azione.
pub(in crate::remotek::cli) struct Registro {
    cartella: PathBuf,
    righe: File,
    consegne: u64,
}

impl Registro {
    /// La cartella si crea 0700; se c'e' dev'essere dell'utente e chiusa agli
    /// altri (nessun permesso per gruppo e altri).
    pub(in crate::remotek::cli) fn apri(cartella: &Path) -> Result<Self, String> {
        let nome = cartella.display();
        match fs::symlink_metadata(cartella) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => DirBuilder::new()
                .mode(0o700)
                .create(cartella)
                .map_err(|e| format!("registro {nome}: {e}"))?,
            Err(e) => return Err(format!("registro {nome}: {e}")),
            Ok(m) if !m.is_dir() || m.uid() != utente() || m.mode() & 0o077 != 0 => {
                return Err(format!(
                    "il registro {nome} non e' una cartella dell'utente chiusa agli altri (0700)"
                ))
            }
            Ok(_) => {}
        }
        let cartella = fs::canonicalize(cartella).map_err(|e| format!("registro {nome}: {e}"))?;
        let righe = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(cartella.join(RIGHE_DEL_REGISTRO))
            .map_err(|e| format!("registro {nome}: {e}"))?;
        Ok(Self {
            cartella,
            righe,
            consegne: 0,
        })
    }

    /// Lo stesso `registro.jsonl` per un altro thread (il custode), che non
    /// salva immagini.
    fn gemello(&self) -> Result<Self, String> {
        Ok(Self {
            cartella: self.cartella.clone(),
            righe: self
                .righe
                .try_clone()
                .map_err(|e| format!("registro: {e}"))?,
            consegne: 0,
        })
    }

    /// Una riga con l'ora UTC, in una sola scrittura (il file e' in append,
    /// le righe di due thread non si mescolano).
    pub(in crate::remotek::cli) fn scrivi(&mut self, mut riga: Value) -> Result<(), String> {
        let ora = hbb_common::chrono::Utc::now()
            .to_rfc3339_opts(hbb_common::chrono::SecondsFormat::Millis, true);
        if let Some(campi) = riga.as_object_mut() {
            campi.insert("ora".to_owned(), ora.into());
        }
        let riga = format!("{riga}\n");
        self.righe
            .write_all(riga.as_bytes())
            .map_err(|e| format!("registro: {e}"))
    }

    /// L'immagine in un file nuovo (PNG, 0600).
    fn salva(&mut self, img: &RgbImage, numero: u64, tipo: &str) -> Result<PathBuf, String> {
        self.consegne += 1;
        let file = self
            .cartella
            .join(format!("{:06}-f{numero}-{tipo}.png", self.consegne));
        let scritto = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)
            .map_err(|e| e.to_string())
            .and_then(|f| {
                let mut w = BufWriter::new(f);
                PngEncoder::new(&mut w)
                    .write_image(img, img.width(), img.height(), image::ColorType::Rgb8)
                    .map_err(|e| e.to_string())?;
                w.flush().map_err(|e| e.to_string())
            });
        scritto.map_err(|e| format!("immagine {}: {e}", file.display()))?;
        Ok(file)
    }

    /// L'elenco consegnato in un file nuovo (JSON, 0600).
    fn salva_elenco(&mut self, elenco: &Value, numero: u64) -> Result<PathBuf, String> {
        self.consegne += 1;
        let file = self
            .cartella
            .join(format!("{:06}-f{numero}-elementi.json", self.consegne));
        let scritto = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)
            .map_err(|e| e.to_string())
            .and_then(|f| {
                let mut w = BufWriter::new(f);
                serde_json::to_writer(&mut w, elenco).map_err(|e| e.to_string())?;
                w.flush().map_err(|e| e.to_string())
            });
        scritto.map_err(|e| format!("elenco {}: {e}", file.display()))?;
        Ok(file)
    }
}

/// Una riga letta dal pilota.
#[derive(Debug, PartialEq)]
pub(in crate::remotek::cli) enum Riga {
    Testo(String),
    TroppoLunga,
    NonUtf8,
}

/// La riga successiva fino a `\n`, al massimo `massimo` byte (il resto di una
/// riga troppo lunga si legge e si butta). `None` alla fine.
pub(in crate::remotek::cli) fn leggi_riga(
    r: &mut impl BufRead,
    massimo: usize,
) -> std::io::Result<Option<Riga>> {
    let (mut riga, mut troppo, mut letto) = (Vec::new(), false, false);
    loop {
        let buf = match r.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if buf.is_empty() {
            if !letto {
                return Ok(None);
            }
            break;
        }
        letto = true;
        let fine = buf.iter().position(|b| *b == b'\n');
        let pezzo = &buf[..fine.unwrap_or(buf.len())];
        if riga.len() + pezzo.len() > massimo {
            troppo = true;
            riga.clear();
        } else if !troppo {
            riga.extend_from_slice(pezzo);
        }
        let usati = fine.map_or(buf.len(), |i| i + 1);
        r.consume(usati);
        if fine.is_some() {
            break;
        }
    }
    if troppo {
        return Ok(Some(Riga::TroppoLunga));
    }
    if riga.last() == Some(&b'\r') {
        riga.pop();
    }
    Ok(Some(
        String::from_utf8(riga).map_or(Riga::NonUtf8, Riga::Testo),
    ))
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "cmd", rename_all = "lowercase")]
pub(in crate::remotek::cli) enum Richiesta {
    Stato,
    Osserva,
    Zoom {
        fotogramma: u64,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
    Agisci {
        fotogramma: u64,
        azioni: Vec<Azione>,
        /// `false`: niente attesa dopo l'ultima azione (esito `non_atteso`).
        #[serde(default = "si")]
        aspetta: bool,
    },
    Elementi,
    Riprendi,
    Chiudi,
}

fn si() -> bool {
    true
}

impl Richiesta {
    fn nome(&self) -> &'static str {
        match self {
            Richiesta::Stato => "stato",
            Richiesta::Osserva => "osserva",
            Richiesta::Zoom { .. } => "zoom",
            Richiesta::Agisci { .. } => "agisci",
            Richiesta::Elementi => "elementi",
            Richiesta::Riprendi => "riprendi",
            Richiesta::Chiudi => "chiudi",
        }
    }

    fn fotogramma(&self) -> Option<u64> {
        match self {
            Richiesta::Zoom { fotogramma, .. } | Richiesta::Agisci { fotogramma, .. } => {
                Some(*fotogramma)
            }
            _ => None,
        }
    }
}

/// Un'azione di `agisci`; coordinate nell'immagine ridotta del fotogramma.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "tipo", rename_all = "lowercase")]
pub(in crate::remotek::cli) enum Azione {
    Clic {
        #[serde(flatten)]
        dove: Dove,
    },
    Doppio {
        #[serde(flatten)]
        dove: Dove,
    },
    Destro {
        #[serde(flatten)]
        dove: Dove,
    },
    Trascina {
        da: [f64; 2],
        a: [f64; 2],
    },
    Scrivi {
        testo: String,
    },
    Tasto {
        nome: String,
        #[serde(default)]
        modificatori: Vec<String>,
    },
    Rotella {
        #[serde(flatten)]
        dove: Dove,
        verso: Verso,
        passi: u32,
    },
}

/// Dove va un clic o la rotella: un punto dell'immagine ridotta (`x` e `y`)
/// o un elemento dell'ultimo elenco (`elemento`), mai tutti e due.
#[derive(Debug, PartialEq, Deserialize)]
pub(in crate::remotek::cli) struct Dove {
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    elemento: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::remotek::cli) enum Verso {
    Su,
    Giu,
}

impl Azione {
    fn nome(&self) -> &'static str {
        match self {
            Azione::Clic { .. } => "clic",
            Azione::Doppio { .. } => "doppio",
            Azione::Destro { .. } => "destro",
            Azione::Trascina { .. } => "trascina",
            Azione::Scrivi { .. } => "scrivi",
            Azione::Tasto { .. } => "tasto",
            Azione::Rotella { .. } => "rotella",
        }
    }

    /// Dove va un clic o la rotella.
    fn dove(&self) -> Option<&Dove> {
        match self {
            Azione::Clic { dove }
            | Azione::Doppio { dove }
            | Azione::Destro { dove }
            | Azione::Rotella { dove, .. } => Some(dove),
            Azione::Trascina { .. } | Azione::Scrivi { .. } | Azione::Tasto { .. } => None,
        }
    }

    /// I punti (immagine ridotta) di un trascinamento: il primo e' quello
    /// della zona.
    fn punti(&self) -> Vec<(f64, f64)> {
        match self {
            Azione::Trascina { da, a } => vec![(da[0], da[1]), (a[0], a[1])],
            _ => Vec::new(),
        }
    }
}

/// alt, ctrl, shift, command, nell'ordine di `Session::input_key`.
pub(in crate::remotek::cli) type Modificatori = [bool; 4];

fn modificatori(nomi: &[String]) -> Result<Modificatori, Errore> {
    let mut m = [false; 4];
    for nome in nomi {
        let i = ["alt", "ctrl", "shift", "command"]
            .iter()
            .position(|n| n == nome)
            .ok_or_else(|| errore("tasto_sconosciuto", format!("modificatore {nome}")))?;
        m[i] = true;
    }
    Ok(m)
}

/// L'input verso il PC: la `Session` vera, una finta nei test.
pub(in crate::remotek::cli) trait Mani: Send {
    fn mouse(&self, mask: i32, x: i32, y: i32);
    fn tasto(&self, nome: &str, m: Modificatori);
    fn testo(&self, testo: &str);
}

impl Mani for Session<super::super::terminale::Gestore> {
    fn mouse(&self, mask: i32, x: i32, y: i32) {
        self.send_mouse(mask, x, y, false, false, false, false);
    }
    fn tasto(&self, nome: &str, [alt, ctrl, shift, command]: Modificatori) {
        self.input_key(nome, false, true, alt, ctrl, shift, command);
    }
    fn testo(&self, testo: &str) {
        self.input_string(testo);
    }
}

/// La chat della sessione verso la persona al PC: la `Session` vera, una
/// finta nei test.
pub(in crate::remotek::cli) trait Chat: Send {
    fn manda(&self, testo: &str);
}

impl Chat for Session<super::super::terminale::Gestore> {
    fn manda(&self, testo: &str) {
        self.send_chat(testo.to_owned());
    }
}

/// L'elenco degli elementi chiesto al PC dalla sessione vera; le risposte
/// arrivano dal `Gestore` nella posta degli `Occhi`. Si chiede solo se la
/// `PeerInfo` del PC lo dichiara (`remotek_elementi`).
struct ElenchiVeri {
    session: Session<super::super::terminale::Gestore>,
    occhi: Arc<Occhi>,
}

impl Elenchi for ElenchiVeri {
    fn chiedi(&self, n: u64) -> bool {
        if !self.occhi.posta.dichiarato() {
            return false;
        }
        let m = crate::remotek::richieste::messaggio(elementi::ID, elementi::richiesta(n));
        self.session.send(Data::Message(m));
        true
    }
    fn risposta(&self, entro: Duration) -> Option<Vec<u8>> {
        self.occhi.posta.prendi(entro)
    }
    fn svuota(&self) {
        self.occhi.posta.svuota();
    }
}

/// Il tempo delle attese: vero, finto nei test.
pub(in crate::remotek::cli) trait Orologio: Send {
    fn ora(&self) -> Duration;
    /// Lo stesso tempo come `Instant`, per la pausa degli `Occhi`.
    fn adesso(&self) -> Instant;
    fn dormi(&self, d: Duration);
}

struct OrologioVero(Instant);

impl Orologio for OrologioVero {
    fn ora(&self) -> Duration {
        self.0.elapsed()
    }
    fn adesso(&self) -> Instant {
        Instant::now()
    }
    fn dormi(&self, d: Duration) {
        // Il thread del pilota, fuori da Tokio.
        std::thread::sleep(d);
    }
}

/// Un'azione pronta: i punti in pixel veri del fotogramma e sul PC.
struct Pronta {
    zona: Option<(usize, usize)>,
    pc: Vec<(i32, i32)>,
}

/// Un errore per il pilota: un codice breve e un testo.
#[derive(Debug, PartialEq)]
pub(in crate::remotek::cli) struct Errore {
    pub(in crate::remotek::cli) codice: &'static str,
    testo: String,
    /// Campi in piu' della risposta (con agisci: indice ed esiti).
    dati: Value,
}

fn errore(codice: &'static str, testo: impl Into<String>) -> Errore {
    Errore {
        codice,
        testo: testo.into(),
        dati: Value::Null,
    }
}

impl Errore {
    fn con(mut self, dati: Value) -> Self {
        self.dati = dati;
        self
    }
}

/// Quello che il pilota usa: i fotogrammi, il registro, la fine.
pub(in crate::remotek::cli) struct Pilota {
    pub(in crate::remotek::cli) occhi: Arc<Occhi>,
    pub(in crate::remotek::cli) registro: Registro,
    pub(in crate::remotek::cli) fine: Sender<Evento>,
    pub(in crate::remotek::cli) mani: Box<dyn Mani>,
    pub(in crate::remotek::cli) orologio: Box<dyn Orologio>,
    pub(in crate::remotek::cli) elenchi: Box<dyn Elenchi>,
    /// L'ultimo elenco consegnato, per le azioni su un elemento.
    elenco: Option<Elenco>,
    /// Il numero (`n`) dell'ultima richiesta di elenco.
    richieste_elenco: u64,
    /// I campi in piu' della riga del registro del comando (con elementi).
    in_piu: Option<Value>,
}

impl Pilota {
    /// La risposta a una riga, registrata; `true` se il pilota chiude.
    pub(in crate::remotek::cli) fn rispondi(&mut self, riga: Riga) -> (Value, bool) {
        let richiesta = match riga {
            Riga::TroppoLunga => Err(errore(
                "riga_troppo_lunga",
                format!("riga oltre {MASSIMO_RIGA} byte"),
            )),
            Riga::NonUtf8 => Err(errore("json_non_valido", "riga non UTF-8")),
            Riga::Testo(t) => serde_json::from_str::<Value>(&t)
                .map_err(|e| errore("json_non_valido", e.to_string()))
                .and_then(|v| {
                    serde_json::from_value::<Richiesta>(v)
                        .map_err(|e| errore("comando_non_valido", e.to_string()))
                }),
        };
        let chiudi = richiesta == Ok(Richiesta::Chiudi);
        let (comando, numero, esito) = match richiesta {
            Ok(r) => {
                let nome = r.nome();
                let chiesto = r.fotogramma().map(Value::from);
                let esito = self.esegui(r);
                let numero = chiesto.or_else(|| {
                    esito
                        .as_ref()
                        .ok()
                        .and_then(|v| v.get("fotogramma").cloned())
                });
                (Some(nome), numero, esito)
            }
            Err(e) => (None, None, Err(e)),
        };
        let mut riga = json!({
            "comando": comando,
            "fotogramma": numero,
            "esito": esito.as_ref().map_or_else(|e| e.codice, |_| "ok"),
        });
        if let (Some(r), Some(Value::Object(piu))) = (riga.as_object_mut(), self.in_piu.take()) {
            r.extend(piu);
        }
        let esito = self
            .registro
            .scrivi(riga)
            .map_err(|e| errore("registro", e))
            .and(esito);
        let risposta = match esito {
            Ok(mut v) => {
                v["ok"] = true.into();
                v
            }
            Err(e) => {
                let mut v = json!({"ok": false, "errore": {"codice": e.codice, "testo": e.testo}});
                if let (Some(v), Value::Object(dati)) = (v.as_object_mut(), e.dati) {
                    v.extend(dati);
                }
                v
            }
        };
        (risposta, chiudi)
    }

    fn esegui(&mut self, richiesta: Richiesta) -> Result<Value, Errore> {
        match richiesta {
            Richiesta::Stato => {
                let ora = self.orologio.adesso();
                let mut v = self.occhi.vista();
                v.al_momento(ora);
                let monitor: Vec<Value> = v
                    .monitor
                    .iter()
                    .enumerate()
                    .map(|(i, m)| json!({"indice": i, "x": m.x, "y": m.y, "larghezza": m.w, "altezza": m.h}))
                    .collect();
                Ok(json!({
                    "collegato": v.collegato,
                    "connessione": v.diretta.map(|d| if d { "diretta" } else { "relay" }),
                    "monitor": monitor,
                    "ultimo_fotogramma": v.numero,
                    "pausa": v.pausa,
                    "fermo": v.fermo,
                    "ripresa_fra_ms": v.ripresa_fra(ora).map(|d| d.as_millis() as u64),
                    "ripreso_da": v.ripreso_da,
                    "fase": v.fase(),
                    "secondi_rimasti": v.secondi_rimasti(ora),
                    "input_bloccato": v.input_bloccato,
                }))
            }
            Richiesta::Osserva => {
                let f = self.occhi.consegna().ok_or_else(|| {
                    errore("nessun_fotogramma", "nessun fotogramma arrivato dal PC")
                })?;
                let img = f.ridotto();
                let file = self
                    .registro
                    .salva(&img, f.numero, "osserva")
                    .map_err(|e| errore("registro", e))?;
                Ok(json!({
                    "file": file,
                    "fotogramma": f.numero,
                    "arrivo": f.ora_di_arrivo(),
                    "monitor": f.monitor,
                    "larghezza": f.w,
                    "altezza": f.h,
                    "larghezza_ridotta": img.width(),
                    "altezza_ridotta": img.height(),
                    "scala": scala(f.w as u32, f.h as u32),
                }))
            }
            Richiesta::Zoom {
                fotogramma,
                x,
                y,
                w,
                h,
            } => {
                let f = self.occhi.tenuto(fotogramma).ok_or_else(|| {
                    errore(
                        "fotogramma_vecchio",
                        format!("fotogramma {fotogramma} non piu' tenuto"),
                    )
                })?;
                let vere = (f.w as u32, f.h as u32);
                let r = rettangolo_al_vero((x, y, w, h), misure_ridotte(vere.0, vere.1), vere)
                    .ok_or_else(|| {
                        errore("fuori_immagine", "rettangolo vuoto o fuori dall'immagine")
                    })?;
                let file = self
                    .registro
                    .salva(&f.ritaglio(r), fotogramma, "zoom")
                    .map_err(|e| errore("registro", e))?;
                Ok(json!({
                    "file": file,
                    "fotogramma": fotogramma,
                    "x": r.x,
                    "y": r.y,
                    "larghezza": r.w,
                    "altezza": r.h,
                }))
            }
            Richiesta::Agisci {
                fotogramma,
                azioni,
                aspetta,
            } => {
                let esito = self.agisci(fotogramma, &azioni, aspetta);
                if schermo_cambiato(&esito) {
                    if let Some(e) = &mut self.elenco {
                        e.vecchio = true;
                    }
                }
                esito
            }
            Richiesta::Elementi => self.elementi(),
            Richiesta::Riprendi => {
                let ora = self.orologio.adesso();
                let mut v = self.occhi.vista();
                v.al_momento(ora);
                if v.fermo {
                    return Err(errore("fermo_persona", TESTO_FERMO));
                }
                if v.pausa {
                    v.riprendi("pilota");
                }
                Ok(json!({}))
            }
            Richiesta::Chiudi => Ok(json!({})),
        }
    }

    /// Un punto dell'immagine ridotta di `f` in pixel veri e sul PC (col
    /// monitor del fotogramma: origine e misure del PC).
    fn al_pc(&self, f: &Fotogramma, (x, y): (f64, f64)) -> Option<((usize, usize), (i32, i32))> {
        let (vw, vh) = (f.w as u32, f.h as u32);
        let (rw, rh) = misure_ridotte(vw, vh);
        let (px, py) = (al_vero(x, rw, vw)?, al_vero(y, rh, vh)?);
        let v = self.occhi.vista();
        let pc = match v.monitor.get(f.monitor) {
            Some(m) if m.w > 0 && m.h > 0 => (
                m.x + (i64::from(px) * i64::from(m.w) / i64::from(vw)) as i32,
                m.y + (i64::from(py) * i64::from(m.h) / i64::from(vh)) as i32,
            ),
            _ => (px as i32, py as i32),
        };
        Some(((px as usize, py as usize), pc))
    }

    /// Dove sta il fotogramma `f` sul PC.
    fn spazio(&self, f: &Fotogramma) -> Spazio {
        let v = self.occhi.vista();
        Spazio::nuovo(v.monitor.get(f.monitor), f.w as u32, f.h as u32)
    }

    /// Il punto di un clic o della rotella in pixel veri e sul PC.
    fn bersaglio(
        &self,
        f: &Fotogramma,
        dove: &Dove,
    ) -> Result<((usize, usize), (i32, i32)), Errore> {
        match (dove.x, dove.y, dove.elemento) {
            (Some(x), Some(y), None) => self
                .al_pc(f, (x, y))
                .ok_or_else(|| errore("fuori_immagine", "punto fuori dall'immagine")),
            (None, None, Some(n)) => self.sull_elemento(f, n),
            _ => Err(errore(
                "azione_non_valida",
                "x e y oppure elemento, non tutti e due",
            )),
        }
    }

    /// Il centro dell'elemento `n` dell'ultimo elenco, se si puo' cliccare.
    fn sull_elemento(
        &self,
        f: &Fotogramma,
        n: u32,
    ) -> Result<((usize, usize), (i32, i32)), Errore> {
        let elenco = self
            .elenco
            .as_ref()
            .ok_or_else(|| errore("nessun_elenco", "chiedi prima elementi"))?;
        if elenco.vecchio {
            return Err(errore(
                "elenco_vecchio",
                "lo schermo e' cambiato dopo l'elenco: chiedi elementi di nuovo",
            ));
        }
        if elenco.fotogramma != f.numero {
            return Err(errore(
                "fotogramma_diverso",
                format!("l'elenco va col fotogramma {}", elenco.fotogramma),
            ));
        }
        let e = (n as usize)
            .checked_sub(1)
            .and_then(|k| elenco.elementi.get(k))
            .ok_or_else(|| errore("elemento_sconosciuto", format!("nessun elemento {n}")))?;
        if !e.abilitato {
            return Err(errore(
                "elemento_disabilitato",
                format!("l'elemento {n} e' disabilitato"),
            ));
        }
        self.spazio(f).centro(e.r).ok_or_else(|| {
            errore(
                "fuori_monitor",
                format!("il centro dell'elemento {n} e' fuori dal monitor osservato"),
            )
        })
    }

    /// L'elenco della finestra in primo piano chiesto al PC, col fotogramma
    /// consegnato al momento della risposta e `r_img` in quel fotogramma.
    fn elementi(&mut self) -> Result<Value, Errore> {
        self.elenco = None;
        if self.occhi.vista().numero == 0 {
            return Err(errore(
                "nessun_fotogramma",
                "nessun fotogramma arrivato dal PC",
            ));
        }
        self.richieste_elenco += 1;
        let n = self.richieste_elenco;
        self.elenchi.svuota();
        if !self.elenchi.chiedi(n) {
            return Err(errore(
                "non_disponibile",
                "il PC non da' l'elenco degli elementi (serve Windows e una versione che lo dichiari)",
            ));
        }
        let scadenza = Instant::now() + ATTESA_ELENCO;
        let risposta = loop {
            let resta = scadenza.saturating_duration_since(Instant::now());
            let dati = match resta.is_zero() {
                false => self.elenchi.risposta(resta),
                true => None,
            }
            .ok_or_else(|| {
                errore(
                    "tempo_scaduto",
                    format!("nessun elenco dal PC entro {} s", ATTESA_ELENCO.as_secs()),
                )
            })?;
            let r = elementi::dal_pc(&dati).map_err(|e| errore("risposta_non_valida", e))?;
            // Una risposta a una richiesta scaduta, arrivata tardi: si scarta.
            if r.n == n {
                break r;
            }
        };
        let elenco = risposta.esito.map_err(|c| errore_del_pc(&c))?;
        let f = self
            .occhi
            .consegna()
            .ok_or_else(|| errore("nessun_fotogramma", "nessun fotogramma arrivato dal PC"))?;
        let spazio = self.spazio(&f);
        let mut lista = Vec::with_capacity(elenco.elementi.len());
        for e in &elenco.elementi {
            let mut v =
                serde_json::to_value(e).map_err(|e| errore("errore_interno", e.to_string()))?;
            if let Some(r) = spazio.r_img(e.r) {
                v["r_img"] = json!(r);
            }
            lista.push(v);
        }
        let mut consegnato = json!({
            "fotogramma": f.numero,
            "finestra": elenco.finestra,
            "tagliato": elenco.tagliato,
            "elementi": lista,
        });
        let file = self
            .registro
            .salva_elenco(&consegnato, f.numero)
            .map_err(|e| errore("registro", e))?;
        consegnato["file"] = json!(file);
        self.in_piu = Some(json!({
            "elementi": elenco.elementi.len(),
            "tagliato": elenco.tagliato,
            "finestra": elenco.finestra,
        }));
        self.elenco = Some(Elenco {
            fotogramma: f.numero,
            elementi: elenco.elementi,
            vecchio: false,
        });
        Ok(consegnato)
    }

    /// Controlla tutte le azioni prima di farne una.
    fn prepara(&self, f: &Fotogramma, azione: &Azione) -> Result<Pronta, Errore> {
        match azione {
            Azione::Tasto {
                nome,
                modificatori: m,
            } => {
                modificatori(m)?;
                if nome.chars().count() != 1 && !KEY_MAP.contains_key(nome.as_str()) {
                    return Err(errore("tasto_sconosciuto", format!("tasto {nome}")));
                }
            }
            Azione::Rotella { passi, .. } if !(1..=MASSIMO_PASSI_ROTELLA).contains(passi) => {
                return Err(errore(
                    "azione_non_valida",
                    format!("passi da 1 a {MASSIMO_PASSI_ROTELLA}"),
                ))
            }
            _ => {}
        }
        let mut pronta = Pronta {
            zona: None,
            pc: Vec::new(),
        };
        if let Some(dove) = azione.dove() {
            let (vero, pc) = self.bersaglio(f, dove)?;
            pronta.zona = Some(vero);
            pronta.pc.push(pc);
        }
        for punto in azione.punti() {
            let (vero, pc) = self
                .al_pc(f, punto)
                .ok_or_else(|| errore("fuori_immagine", "punto fuori dall'immagine"))?;
            pronta.zona.get_or_insert(vero);
            pronta.pc.push(pc);
        }
        Ok(pronta)
    }

    fn mouse(&self, mask: i32, (x, y): (i32, i32)) {
        self.occhi.input(Instant::now());
        self.mani.mouse(mask, x, y);
    }

    fn fai(&self, azione: &Azione, pc: &[(i32, i32)]) {
        let tasto = |b: i32, n: usize| {
            self.mouse(MOUSE_TYPE_MOVE, pc[0]);
            for _ in 0..n {
                self.mouse(MOUSE_TYPE_DOWN | b << 3, pc[0]);
                self.mouse(MOUSE_TYPE_UP | b << 3, pc[0]);
            }
        };
        match azione {
            Azione::Clic { .. } => tasto(MOUSE_BUTTON_LEFT, 1),
            Azione::Doppio { .. } => tasto(MOUSE_BUTTON_LEFT, 2),
            Azione::Destro { .. } => tasto(MOUSE_BUTTON_RIGHT, 1),
            Azione::Trascina { .. } => {
                let ((x0, y0), (x1, y1)) = (pc[0], pc[1]);
                self.mouse(MOUSE_TYPE_MOVE, pc[0]);
                self.mouse(MOUSE_TYPE_DOWN | MOUSE_BUTTON_LEFT << 3, pc[0]);
                for k in 1..=PASSI_TRASCINA {
                    self.orologio.dormi(PAUSA_TRASCINA);
                    let punto = (
                        x0 + (x1 - x0) * k / PASSI_TRASCINA,
                        y0 + (y1 - y0) * k / PASSI_TRASCINA,
                    );
                    self.mouse(MOUSE_TYPE_MOVE, punto);
                }
                self.mouse(MOUSE_TYPE_UP | MOUSE_BUTTON_LEFT << 3, pc[1]);
            }
            Azione::Rotella { verso, passi, .. } => {
                self.mouse(MOUSE_TYPE_MOVE, pc[0]);
                // Come il client Flutter: un passo verso il basso e' -1.
                let dy = if *verso == Verso::Su { 1 } else { -1 };
                for _ in 0..*passi {
                    self.mouse(MOUSE_TYPE_WHEEL, (0, dy));
                }
            }
            Azione::Scrivi { testo } => {
                self.occhi.input(Instant::now());
                self.mani.testo(testo);
            }
            Azione::Tasto {
                nome,
                modificatori: m,
            } => {
                self.occhi.input(Instant::now());
                // Gia' controllati in `prepara`.
                self.mani.tasto(nome, modificatori(m).unwrap_or_default());
            }
        }
    }

    /// La pausa per la persona (col conto gia' guardato): il codice e il testo.
    fn in_pausa(&self) -> Option<(&'static str, &'static str)> {
        let ora = self.orologio.adesso();
        let mut v = self.occhi.vista();
        v.al_momento(ora);
        match (v.pausa, v.fermo) {
            (_, true) => Some(("fermo_persona", TESTO_FERMO)),
            (true, false) => Some(("pausa_persona", TESTO_PAUSA)),
            (false, false) => None,
        }
    }

    /// Le azioni in ordine; si ferma prima di un'azione col mouse se la zona
    /// e' cambiata dal fotogramma `numero` o se una persona ha preso il mouse.
    /// Senza `aspetta` risponde subito dopo l'ultima azione: su uno schermo che
    /// si muove sempre il pilota torna a guardare senza perdere fino a `TETTO`.
    fn agisci(
        &mut self,
        numero: u64,
        azioni: &[Azione],
        aspetta: bool,
    ) -> Result<Value, Errore> {
        if self.occhi.vista().input_bloccato {
            return Err(errore("input_bloccato", TESTO_BLOCCATO));
        }
        if let Some((codice, testo)) = self.in_pausa() {
            return Err(errore(codice, testo));
        }
        let f = self.occhi.tenuto(numero).ok_or_else(|| {
            errore(
                "fotogramma_vecchio",
                format!("fotogramma {numero} non piu' tenuto"),
            )
        })?;
        let mut pronte = Vec::with_capacity(azioni.len());
        for (i, azione) in azioni.iter().enumerate() {
            pronte.push(
                self.prepara(&f, azione)
                    .map_err(|e| e.con(json!({"indice": i})))?,
            );
        }
        let mut esiti = Vec::new();
        for (i, (azione, pronta)) in azioni.iter().zip(&pronte).enumerate() {
            let ferma = |codice, testo: &str, esiti: &Vec<Value>, ultimo: u64| {
                errore(codice, testo).con(json!({
                    "indice": i,
                    "esiti": esiti,
                    "fotogramma": numero,
                    "ultimo_fotogramma": ultimo,
                }))
            };
            let ultimo = self.occhi.vista().ultimo.clone();
            let n = ultimo.as_ref().map_or(0, |u| u.numero);
            // Il PC puo' bloccare l'input a meta' (l'azione prima ha aperto l'UAC).
            if self.occhi.vista().input_bloccato {
                return Err(ferma("input_bloccato", TESTO_BLOCCATO, &esiti, n));
            }
            if let Some((codice, testo)) = self.in_pausa() {
                return Err(ferma(codice, testo, &esiti, n));
            }
            if let (Some((x, y)), Some(u)) = (pronta.zona, &ultimo) {
                if zona_cambiata(&f, u, x, y) {
                    return Err(ferma(
                        "zona_cambiata",
                        "lo schermo attorno al punto e' cambiato: osserva di nuovo",
                        &esiti,
                        n,
                    ));
                }
            }
            let mut attesa = Attesa::nuova(self.orologio.ora(), self.occhi.miniatura());
            self.fai(azione, &pronta.pc);
            let esito = if aspetta || i + 1 < azioni.len() {
                loop {
                    self.orologio.dormi(OGNI_MINIATURA);
                    if let Some(e) = attesa.passo(self.orologio.ora(), self.occhi.miniatura()) {
                        break e;
                    }
                }
            } else {
                Esito::NonAtteso
            };
            let mut riga = json!({
                "azione": azione.nome(),
                "indice": i,
                "fotogramma": numero,
                "esito": esito.nome(),
            });
            // Il testo puo' essere una password: solo la lunghezza (ADR-0039).
            if let Azione::Scrivi { testo } = azione {
                riga["lunghezza"] = testo.chars().count().into();
            }
            // L'esito prima del registro: un errore del registro dopo
            // un'azione fatta lo riporta lo stesso (e l'elenco invecchia).
            esiti.push(json!({
                "indice": i,
                "tipo": azione.nome(),
                "esito": esito.nome(),
                "cambiato_ms": attesa.cambiato_dopo().map(|d| d.as_millis() as u64),
            }));
            self.registro
                .scrivi(riga)
                .map_err(|e| ferma("registro", &e, &esiti, n))?;
        }
        Ok(json!({
            "fotogramma": numero,
            "esiti": esiti,
            "ultimo_fotogramma": self.occhi.vista().numero,
        }))
    }
}

/// Un `agisci` ha cambiato lo schermo: un'azione con un esito diverso da
/// `nessun_cambiamento`, o la zona cambiata prima di un'azione.
fn schermo_cambiato(esito: &Result<Value, Errore>) -> bool {
    let (esiti, zona) = match esito {
        Ok(v) => (v.get("esiti"), false),
        Err(e) => (e.dati.get("esiti"), e.codice == "zona_cambiata"),
    };
    zona || esiti
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|e| e["esito"] != "nessun_cambiamento"))
}

/// Gli errori che il PC puo' mandare; gli altri arrivano come `errore_pc`.
const ERRORI_DEL_PC: [&str; 7] = [
    "tempo_scaduto",
    "occupato",
    "schermo_bloccato",
    "nessuna_finestra",
    "finestra_illeggibile",
    "non_disponibile",
    "errore_interno",
];

/// L'errore del PC per il pilota.
fn errore_del_pc(codice: &str) -> Errore {
    match ERRORI_DEL_PC.iter().copied().find(|c| *c == codice) {
        Some(c) => errore(c, format!("il PC risponde {c}")),
        None => errore("errore_pc", format!("il PC risponde {codice}")),
    }
}

/// Il conto della pausa finito, i messaggi per la chat e le righe del
/// registro della pausa: anche se il pilota non chiede niente.
fn custodisci(occhi: &Occhi, ora: Instant, chat: &dyn Chat, registro: &mut Registro) {
    let (messaggi, righe) = occhi.da_fare(ora);
    for m in messaggi {
        chat.manda(m.testo());
    }
    for riga in righe {
        if let Err(e) = registro.scrivi(riga) {
            eprintln!("remotek-cli: {e}");
        }
    }
}

fn custode(occhi: Arc<Occhi>, chat: Box<dyn Chat>, mut registro: Registro) {
    // Un thread fuori da Tokio, fino all'uscita del CLI.
    std::thread::spawn(move || loop {
        std::thread::sleep(PASSO_CUSTODE);
        custodisci(&occhi, Instant::now(), &*chat, &mut registro);
    });
}

/// Un pilota alla volta: chi si collega mentre un altro e' servito riceve
/// l'errore `occupato`.
fn ascolta(ascolto: UnixListener, pilota: Arc<Mutex<Pilota>>) {
    std::thread::spawn(move || {
        for flusso in ascolto.incoming() {
            let flusso = match flusso {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("remotek-cli: socket: {e}");
                    continue;
                }
            };
            let pilota = pilota.clone();
            std::thread::spawn(move || match pilota.try_lock() {
                Ok(mut p) => servi(flusso, &mut p),
                Err(TryLockError::Poisoned(p)) => servi(flusso, &mut p.into_inner()),
                Err(TryLockError::WouldBlock) => {
                    let risposta = json!({"ok": false, "errore": {"codice": "occupato", "testo": "c'e' gia' un pilota collegato"}});
                    // Il secondo pilota se n'e' gia' andato: niente da fare.
                    writeln!(&flusso, "{risposta}").ok();
                }
            });
        }
    });
}

fn servi(flusso: UnixStream, pilota: &mut Pilota) {
    let mut scrittore = match flusso.try_clone() {
        Ok(s) => s,
        Err(e) => return eprintln!("remotek-cli: socket: {e}"),
    };
    let mut lettore = BufReader::new(flusso);
    loop {
        let riga = match leggi_riga(&mut lettore, MASSIMO_RIGA) {
            Ok(Some(r)) => r,
            Ok(None) => return,
            Err(e) => return eprintln!("remotek-cli: socket: {e}"),
        };
        let (risposta, chiudi) = pilota.rispondi(riga);
        if let Err(e) = writeln!(scrittore, "{risposta}") {
            return eprintln!("remotek-cli: socket: {e}");
        }
        if chiudi {
            // Fallisce solo se il CLI sta gia' uscendo.
            pilota.fine.send(Evento::FineInput).ok();
            return;
        }
    }
}

/// Dove mandare la fine della sessione: vuoto finche' la sessione non c'e'.
type Fine = Arc<Mutex<Option<Sender<Evento>>>>;

/// Dopo SIGINT o SIGTERM: con la sessione, la fine come `chiudi` (`true`);
/// prima (login all'API, collegamento) toglie il socket e restituisce
/// `false`, e il chiamante esce.
fn dopo_il_segnale(fine: &Fine, socket: &Path) -> bool {
    let tx = fine
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    match tx {
        // Fallisce solo se il CLI sta gia' uscendo.
        Some(tx) => {
            drop(tx.send(Evento::FineInput));
            true
        }
        None => {
            drop(SocketDaTogliere(socket.to_owned()));
            false
        }
    }
}

/// SIGINT e SIGTERM chiudono come `chiudi`, anche prima della sessione:
/// gestiti da subito dopo la creazione del socket.
fn ai_segnali(fine: Fine, socket: PathBuf) {
    std::thread::spawn(move || {
        let esito = super::super::nel_runtime(async {
            let mut termina =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .map_err(|e| format!("segnali: {e}"))?;
            tokio::select! {
                r = tokio::signal::ctrl_c() => r.map_err(|e| format!("segnali: {e}")),
                _ = termina.recv() => Ok(()),
            }
        });
        match esito {
            Ok(()) if !dopo_il_segnale(&fine, &socket) => std::process::exit(0),
            Ok(()) => {}
            Err(e) => eprintln!("remotek-cli: {e}"),
        }
    });
}

/// Gli eventi della sessione fino alla fine: 0 se chiude il pilota (o un
/// segnale), `USCITA_DURATA` se il PC chiude alla fine della durata,
/// `USCITA_CADUTA` se la sessione cade altrimenti dopo il collegamento, un
/// errore (uscita 1) se non si collega entro `attesa`. Al collegamento la
/// fase: senza la dichiarazione del PC (fase A) lo scrive su stderr.
pub(in crate::remotek::cli) fn attendi(
    occhi: &Occhi,
    eventi: &Receiver<Evento>,
    attesa: Duration,
    rifiuta_non_cifrata: impl Fn(),
) -> Result<i32, String> {
    let mut scadenza = Some(Instant::now() + attesa);
    let mut avvisato = false;
    loop {
        let evento = match scadenza {
            Some(s) => match eventi.recv_timeout(s.saturating_duration_since(Instant::now())) {
                Ok(e) => e,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!(
                        "nessuna risposta entro {} secondi",
                        attesa.as_secs()
                    ))
                }
                Err(RecvTimeoutError::Disconnected) => return Err("sessione chiusa".to_owned()),
            },
            None => eventi
                .recv()
                .unwrap_or_else(|_| Evento::Errore("sessione chiusa".to_owned())),
        };
        match evento {
            Evento::Attesa if !avvisato => {
                eprintln!("remotek-cli: in attesa che il cliente accetti");
                avvisato = true;
            }
            Evento::NonCifrata => {
                rifiuta_non_cifrata();
                return Err("connessione non cifrata da un capo all'altro: rifiutata".to_owned());
            }
            Evento::Connesso(fase_b) if scadenza.is_some() => {
                occhi.vista().collegata(fase_b, Instant::now());
                scadenza = None;
                eprintln!("remotek-cli: collegato");
                if !fase_b {
                    eprintln!("remotek-cli: il PC non dichiara lo schermo dell'agente: ignora il lasciapassare e il cliente ha accettato come per un tecnico (fase A); aggiornare {} sul PC", super::super::marchio());
                }
            }
            Evento::Errore(e)
                if scadenza.is_none() && e.ends_with(crate::remotek::schermo::MOTIVO_DURATA) =>
            {
                occhi.vista().collegato = false;
                eprintln!("remotek-cli: {}", crate::remotek::schermo::MOTIVO_DURATA);
                return Ok(USCITA_DURATA);
            }
            Evento::Errore(e) if scadenza.is_none() => {
                occhi.vista().collegato = false;
                eprintln!("remotek-cli: sessione caduta: {e}");
                return Ok(USCITA_CADUTA);
            }
            Evento::Errore(e) => return Err(e),
            Evento::FineInput => return Ok(0),
            _ => {}
        }
    }
}

/// `schermo <ID>`: prima l'elenco, il registro e il socket (uscita 2), poi
/// l'accesso dell'account (`verifica`, uscita 1), poi il lasciapassare di
/// schermo (`lasciapassare`, uscita 1 col messaggio dell'API), poi la sessione.
#[allow(clippy::too_many_arguments)]
pub(in crate::remotek::cli) fn schermo(
    id: &str,
    socket: &Path,
    registro: &Path,
    ammessi: &Path,
    relay: bool,
    attesa: u64,
    verifica: impl FnOnce() -> Result<(), String>,
    lasciapassare: impl FnOnce() -> Result<String, String>,
) -> i32 {
    let uso = |e: String| {
        eprintln!("remotek-cli: {e}");
        super::super::USCITA_USO
    };
    match fs::read_to_string(ammessi) {
        Ok(elenco) if ammesso(&elenco, id) => {}
        Ok(_) => return uso(format!("il PC {id} non e' nell'elenco --ammessi")),
        Err(e) => return uso(format!("elenco --ammessi {}: {e}", ammessi.display())),
    }
    if LocalConfig::get_bool_option(OPTION_ALLOW_AUTO_RECORD_OUTGOING) {
        return uso(
            "la registrazione automatica delle sessioni e' accesa: il CLI non registra".to_owned(),
        );
    }
    let (registro, gemello) = match Registro::apri(registro).and_then(|r| Ok((r.gemello()?, r))) {
        Ok((g, r)) => (r, g),
        Err(e) => return uso(e),
    };
    let ascolto = match crea_socket(socket) {
        Ok(a) => a,
        Err(e) => return uso(e),
    };
    let _togli = SocketDaTogliere(socket.to_owned());
    let segnale: Fine = Arc::default();
    ai_segnali(segnale.clone(), socket.to_owned());
    let occhi = Arc::new(Occhi::default());
    let chiedi = || {
        let l = lasciapassare()?;
        let durata = super::durata_del_lasciapassare(&l)
            .ok_or("l'API non ha dato un lasciapassare di schermo")?;
        occhi.vista().durata = Some(Duration::from_secs(durata.into()));
        Ok(l)
    };
    let esito = verifica().and_then(|()| {
        con_sessione(
            id,
            false,
            false,
            relay,
            Some(occhi.clone()),
            Some(chiedi),
            |session, eventi, fine| {
                let pilota = Pilota {
                    occhi: occhi.clone(),
                    registro,
                    fine: fine.clone(),
                    mani: Box::new(session.clone()),
                    orologio: Box::new(OrologioVero(Instant::now())),
                    elenchi: Box::new(ElenchiVeri {
                        session: session.clone(),
                        occhi: occhi.clone(),
                    }),
                    elenco: None,
                    richieste_elenco: 0,
                    in_piu: None,
                };
                ascolta(ascolto, Arc::new(Mutex::new(pilota)));
                custode(occhi.clone(), Box::new(session.clone()), gemello);
                *segnale
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(fine);
                attendi(&occhi, eventi, Duration::from_secs(attesa), || {
                    session.send(Data::RejectInsecureConnection)
                })
            },
        )
    });
    esito.unwrap_or_else(|e| {
        eprintln!("remotek-cli: {e}");
        super::super::USCITA_ERRORE
    })
}

#[cfg(test)]
mod tests {
    use super::super::elenco::SenzaElenchi;
    use super::super::tests::immagine;
    use super::super::{Messaggio, CHAT_FERMO, CHAT_PAUSA, CHAT_RIPARTITO, CONTO_PAUSA};
    use super::*;
    use std::io::Read;

    /// Una cartella nuova 0700 (la cartella temporanea e' scrivibile da tutti).
    pub(in crate::remotek::cli) fn cartella(nome: &str) -> PathBuf {
        let c = std::env::temp_dir().join(format!("remotek-schermo-{}-{nome}", std::process::id()));
        fs::remove_dir_all(&c).ok();
        DirBuilder::new().mode(0o700).create(&c).unwrap();
        c
    }

    fn modo(p: &Path) -> u32 {
        fs::symlink_metadata(p).unwrap().mode() & 0o777
    }

    #[test]
    fn l_elenco_degli_ammessi() {
        let elenco = "# VM di prova\n\n  123456789  \n987654321\n#111222333\n";
        assert!(ammesso(elenco, "123456789"));
        assert!(ammesso(elenco, "987654321"));
        assert!(!ammesso(elenco, "111222333"));
        assert!(!ammesso(elenco, "12345678"));
        assert!(!ammesso(elenco, ""));
        assert!(!ammesso("", "123456789"));
    }

    #[test]
    fn il_socket_e_0600_e_mai_su_un_percorso_che_esiste() {
        let c = cartella("socket");
        let p = c.join("pilota.sock");
        let ascolto = crea_socket(&p).unwrap();
        assert_eq!(modo(&p), 0o600);
        assert!(crea_socket(&p).unwrap_err().contains("esiste"));
        drop(ascolto);
        drop(SocketDaTogliere(p.clone()));
        assert!(p.symlink_metadata().is_err());
        fs::write(&p, "").unwrap();
        assert!(crea_socket(&p).is_err());
        // Una cartella scrivibile da altri no.
        let aperta = c.join("aperta");
        fs::create_dir(&aperta).unwrap();
        fs::set_permissions(&aperta, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(crea_socket(&aperta.join("s"))
            .unwrap_err()
            .contains("scrivibile"));
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn la_cartella_del_registro() {
        let c = cartella("registro");
        let r = c.join("nuovo");
        let mut registro = Registro::apri(&r).unwrap();
        assert_eq!(modo(&r), 0o700);
        assert_eq!(modo(&r.join(RIGHE_DEL_REGISTRO)), 0o600);
        registro.scrivi(json!({"comando": "stato"})).unwrap();
        let riga = fs::read_to_string(r.join(RIGHE_DEL_REGISTRO)).unwrap();
        let v: Value = serde_json::from_str(riga.trim()).unwrap();
        assert_eq!(v["comando"], "stato");
        assert!(v["ora"].as_str().unwrap().ends_with('Z'));
        // Riaperta, si aggiunge.
        assert!(Registro::apri(&r).is_ok());
        fs::set_permissions(&r, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Registro::apri(&r).is_err());
        fs::write(c.join("file"), "").unwrap();
        assert!(Registro::apri(&c.join("file")).is_err());
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn righe_lunghe_e_finali() {
        let mut testo = format!("a\r\n{}\nb\n", "x".repeat(20)).into_bytes();
        testo.extend_from_slice(b"\xffc");
        let mut dati = std::io::Cursor::new(testo);
        let mut r = BufReader::with_capacity(4, &mut dati);
        assert_eq!(
            leggi_riga(&mut r, 10).unwrap(),
            Some(Riga::Testo("a".into()))
        );
        assert_eq!(leggi_riga(&mut r, 10).unwrap(), Some(Riga::TroppoLunga));
        assert_eq!(
            leggi_riga(&mut r, 10).unwrap(),
            Some(Riga::Testo("b".into()))
        );
        assert_eq!(leggi_riga(&mut r, 10).unwrap(), Some(Riga::NonUtf8));
        assert_eq!(leggi_riga(&mut r, 10).unwrap(), None);
    }

    /// Le mani finte scrivono cosa manderebbero al PC.
    #[derive(Clone, Default)]
    pub(in crate::remotek::cli) struct ManiFinte(Arc<Mutex<Vec<String>>>);

    impl Mani for ManiFinte {
        fn mouse(&self, mask: i32, x: i32, y: i32) {
            self.0.lock().unwrap().push(format!("mouse {mask} {x} {y}"));
        }
        fn tasto(&self, nome: &str, m: Modificatori) {
            self.0.lock().unwrap().push(format!("tasto {nome} {m:?}"));
        }
        fn testo(&self, testo: &str) {
            self.0.lock().unwrap().push(format!("testo {testo}"));
        }
    }

    /// Un orologio che avanza solo quando si dorme.
    struct OrologioFinto(Instant, Mutex<Duration>);

    impl Orologio for OrologioFinto {
        fn ora(&self) -> Duration {
            *self.1.lock().unwrap()
        }
        fn adesso(&self) -> Instant {
            self.0 + self.ora()
        }
        fn dormi(&self, d: Duration) {
            *self.1.lock().unwrap() += d;
        }
    }

    pub(in crate::remotek::cli) fn pilota(
        nome: &str,
    ) -> (Pilota, Receiver<Evento>, PathBuf, ManiFinte) {
        let c = cartella(nome);
        let (fine, eventi) = std::sync::mpsc::channel();
        let mani = ManiFinte::default();
        let pilota = Pilota {
            occhi: Arc::new(Occhi::default()),
            registro: Registro::apri(&c).unwrap(),
            fine,
            mani: Box::new(mani.clone()),
            orologio: Box::new(OrologioFinto(Instant::now(), Mutex::new(Duration::ZERO))),
            elenchi: Box::new(SenzaElenchi),
            elenco: None,
            richieste_elenco: 0,
            in_piu: None,
        };
        (pilota, eventi, c, mani)
    }

    pub(in crate::remotek::cli) fn chiedi(p: &mut Pilota, riga: &str) -> Value {
        p.rispondi(Riga::Testo(riga.to_owned())).0
    }

    #[test]
    fn dal_socket_errori_senza_perdere_il_pilota() {
        let (mut p, eventi, c, _) = pilota("socket-righe");
        let (mut noi, loro) = UnixStream::pair().unwrap();
        let servito = std::thread::spawn(move || servi(loro, &mut p));
        let lunga = format!(
            "{{\"cmd\":\"stato\",\"x\":\"{}\"}}",
            "x".repeat(MASSIMO_RIGA)
        );
        for riga in [
            "non json",
            &lunga,
            "{\"cmd\":\"vola\"}",
            "[1]",
            "{\"cmd\":\"stato\"}",
            "{\"cmd\":\"chiudi\"}",
        ] {
            writeln!(noi, "{riga}").unwrap();
        }
        let mut risposte = String::new();
        noi.read_to_string(&mut risposte).unwrap();
        servito.join().unwrap();
        let risposte: Vec<Value> = risposte
            .lines()
            .map(|r| serde_json::from_str(r).unwrap())
            .collect();
        let codici: Vec<&Value> = risposte.iter().map(|r| &r["errore"]["codice"]).collect();
        assert_eq!(
            codici[..4],
            [
                "json_non_valido",
                "riga_troppo_lunga",
                "comando_non_valido",
                "comando_non_valido"
            ]
        );
        assert_eq!(risposte[4]["ok"], true);
        assert_eq!(risposte[4]["collegato"], false);
        assert_eq!(risposte[4]["ultimo_fotogramma"], 0);
        assert_eq!(risposte[5]["ok"], true);
        assert!(matches!(eventi.try_recv(), Ok(Evento::FineInput)));
        let righe = fs::read_to_string(c.join(RIGHE_DEL_REGISTRO)).unwrap();
        assert_eq!(righe.lines().count(), 6);
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn osserva_e_zoom() {
        let (mut p, _eventi, c, _) = pilota("osserva");
        let r = chiedi(&mut p, r#"{"cmd":"osserva"}"#);
        assert_eq!(r["errore"]["codice"], "nessun_fotogramma");
        p.occhi.arrivato(0, &immagine(1920, 1080, 64));
        let r = chiedi(&mut p, r#"{"cmd":"osserva"}"#);
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(
            (r["fotogramma"].as_u64(), r["larghezza"].as_u64()),
            (Some(1), Some(1920))
        );
        assert_eq!(
            (
                r["larghezza_ridotta"].as_u64(),
                r["altezza_ridotta"].as_u64()
            ),
            (Some(1280), Some(720))
        );
        let file = PathBuf::from(r["file"].as_str().unwrap());
        assert!(file.starts_with(fs::canonicalize(&c).unwrap()));
        assert_eq!(modo(&file), 0o600);
        assert_eq!(
            image::open(&file).unwrap().to_rgb8().dimensions(),
            (1280, 720)
        );
        // Lo stesso fotogramma due volte: due file.
        let r2 = chiedi(&mut p, r#"{"cmd":"osserva"}"#);
        assert_ne!(r2["file"], r["file"]);
        let z = chiedi(
            &mut p,
            r#"{"cmd":"zoom","fotogramma":1,"x":100,"y":50,"w":20,"h":10}"#,
        );
        assert_eq!(
            (
                z["x"].as_u64(),
                z["y"].as_u64(),
                z["larghezza"].as_u64(),
                z["altezza"].as_u64()
            ),
            (Some(150), Some(75), Some(30), Some(15))
        );
        let zoom = image::open(z["file"].as_str().unwrap()).unwrap().to_rgb8();
        assert_eq!(zoom.get_pixel(0, 0).0, [150, 75, (150 + 75) as u8]);
        let fuori = chiedi(
            &mut p,
            r#"{"cmd":"zoom","fotogramma":1,"x":1270,"y":0,"w":20,"h":10}"#,
        );
        assert_eq!(fuori["errore"]["codice"], "fuori_immagine");
        let vecchio = chiedi(
            &mut p,
            r#"{"cmd":"zoom","fotogramma":7,"x":0,"y":0,"w":1,"h":1}"#,
        );
        assert_eq!(vecchio["errore"]["codice"], "fotogramma_vecchio");
        let righe = fs::read_to_string(c.join(RIGHE_DEL_REGISTRO)).unwrap();
        let righe: Vec<Value> = righe
            .lines()
            .map(|r| serde_json::from_str(r).unwrap())
            .collect();
        assert_eq!(
            (&righe[0]["comando"], &righe[0]["esito"]),
            (&json!("osserva"), &json!("nessun_fotogramma"))
        );
        assert_eq!(
            (&righe[1]["fotogramma"], &righe[1]["esito"]),
            (&json!(1), &json!("ok"))
        );
        assert_eq!(righe[4]["esito"], "fuori_immagine");
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn la_fine_della_sessione() {
        let occhi = Occhi::default();
        let codice = |eventi: Vec<Evento>| {
            let (tx, rx) = std::sync::mpsc::channel();
            for e in eventi {
                tx.send(e).unwrap();
            }
            drop(tx);
            attendi(&occhi, &rx, Duration::from_secs(5), || {})
        };
        assert_eq!(
            codice(vec![
                Evento::Attesa,
                Evento::Connesso(true),
                Evento::FineInput
            ]),
            Ok(0)
        );
        assert_eq!(
            codice(vec![
                Evento::Connesso(true),
                Evento::Errore("chiusa".into())
            ]),
            Ok(USCITA_CADUTA)
        );
        assert!(!occhi.vista().collegato);
        assert_eq!(
            codice(vec![Evento::Errore("rifiutato".into())]),
            Err("rifiutato".into())
        );
        assert!(codice(vec![Evento::NonCifrata]).is_err());
        // Il canale chiuso dopo il collegamento e' una caduta.
        assert_eq!(codice(vec![Evento::Connesso(true)]), Ok(USCITA_CADUTA));
        let (_tx, rx) = std::sync::mpsc::channel();
        assert!(attendi(&occhi, &rx, Duration::from_millis(10), || {})
            .unwrap_err()
            .contains("entro"));
    }

    #[test]
    fn fase_col_pc_vecchio_e_nuovo_e_uscita_alla_durata() {
        let (mut p, _, c, _) = pilota("fase");
        let manda = |p: &Pilota, eventi: Vec<Evento>| {
            let (tx, rx) = std::sync::mpsc::channel();
            for e in eventi {
                tx.send(e).unwrap();
            }
            drop(tx);
            attendi(&p.occhi, &rx, Duration::from_secs(5), || {})
        };
        let stato = chiedi(&mut p, r#"{"cmd":"stato"}"#);
        assert_eq!(
            (&stato["fase"], &stato["secondi_rimasti"]),
            (&json!(null), &json!(null))
        );
        p.occhi.vista().durata = Some(Duration::from_secs(600));
        // Il PC del -14 non dichiara lo schermo: fase A, senza secondi.
        assert_eq!(manda(&p, vec![Evento::Connesso(false)]), Ok(USCITA_CADUTA));
        let stato = chiedi(&mut p, r#"{"cmd":"stato"}"#);
        assert_eq!(
            (&stato["fase"], &stato["secondi_rimasti"]),
            (&json!("A"), &json!(null))
        );
        // Il PC nuovo: fase B, i secondi dal collegamento; alla fine della
        // durata il PC chiude e il CLI esce col suo codice.
        let durata = format!(
            "Connection Error: {}",
            crate::remotek::schermo::MOTIVO_DURATA
        );
        assert_eq!(
            manda(
                &p,
                vec![Evento::Connesso(true), Evento::Errore(durata.clone())]
            ),
            Ok(USCITA_DURATA)
        );
        let stato = chiedi(&mut p, r#"{"cmd":"stato"}"#);
        assert_eq!(stato["fase"], json!("B"));
        assert!(
            (599..=600).contains(&stato["secondi_rimasti"].as_u64().unwrap()),
            "{stato}"
        );
        // Prima del collegamento lo stesso testo e' un errore qualunque.
        assert_eq!(manda(&p, vec![Evento::Errore(durata.clone())]), Err(durata));
        fs::remove_dir_all(c).ok();
    }

    /// Un fotogramma 1920x1080 sul secondo monitor (x 1920), consegnato.
    fn con_fotogramma(nome: &str) -> (Pilota, PathBuf, ManiFinte) {
        let (p, _, c, mani) = pilota(nome);
        p.occhi.monitor(&[
            DisplayInfo {
                width: 1920,
                height: 1080,
                ..Default::default()
            },
            DisplayInfo {
                x: 1920,
                width: 1920,
                height: 1080,
                ..Default::default()
            },
        ]);
        p.occhi.arrivato(1, &immagine(1920, 1080, 1));
        assert_eq!(p.occhi.consegna().unwrap().numero, 1);
        (p, c, mani)
    }

    use super::super::tests::bianco;
    use hbb_common::message_proto::DisplayInfo;

    #[test]
    fn agisci_riporta_le_coordinate_e_registra() {
        let (mut p, c, mani) = con_fotogramma("agisci");
        let r = chiedi(
            &mut p,
            r#"{"cmd":"agisci","fotogramma":1,"azioni":[
            {"tipo":"clic","x":640,"y":360},
            {"tipo":"scrivi","testo":"Segreta!123"},
            {"tipo":"tasto","nome":"VK_C","modificatori":["ctrl"]},
            {"tipo":"rotella","x":0,"y":719,"verso":"giu","passi":2}]}"#,
        );
        assert_eq!(r["ok"], true, "{r}");
        let esiti: Vec<&str> = r["esiti"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["esito"].as_str().unwrap())
            .collect();
        assert_eq!(esiti, ["nessun_cambiamento"; 4]);
        // (640, 360) ridotto e' il pixel vero (960, 540), sul PC 1920 + 960.
        let sinistro = MOUSE_BUTTON_LEFT << 3;
        assert_eq!(
            *mani.0.lock().unwrap(),
            [
                format!("mouse {MOUSE_TYPE_MOVE} 2880 540"),
                format!("mouse {} 2880 540", MOUSE_TYPE_DOWN | sinistro),
                format!("mouse {} 2880 540", MOUSE_TYPE_UP | sinistro),
                "testo Segreta!123".to_owned(),
                "tasto VK_C [false, true, false, false]".to_owned(),
                format!("mouse {MOUSE_TYPE_MOVE} 1920 1079"),
                format!("mouse {MOUSE_TYPE_WHEEL} 0 -1"),
                format!("mouse {MOUSE_TYPE_WHEEL} 0 -1"),
            ]
        );
        let righe = fs::read_to_string(c.join(RIGHE_DEL_REGISTRO)).unwrap();
        assert!(!righe.contains("Segreta"), "{righe}");
        let righe: Vec<Value> = righe
            .lines()
            .map(|r| serde_json::from_str(r).unwrap())
            .collect();
        assert_eq!(righe.len(), 5);
        assert_eq!(
            (&righe[1]["azione"], &righe[1]["lunghezza"]),
            (&json!("scrivi"), &json!(11))
        );
        assert_eq!(
            (
                &righe[4]["comando"],
                &righe[4]["fotogramma"],
                &righe[4]["esito"]
            ),
            (&json!("agisci"), &json!(1), &json!("ok"))
        );
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn agisci_senza_attesa_risponde_subito_dopo_l_ultima_azione() {
        let (mut p, c, mani) = con_fotogramma("senza-attesa");
        // Una sola azione: nessun tempo passa. Con `true` o senza, si aspetta.
        for (aspetta, esito, ms) in [
            (r#","aspetta":false"#, "non_atteso", 0),
            (r#","aspetta":true"#, "nessun_cambiamento", 1000),
            ("", "nessun_cambiamento", 1000),
        ] {
            let prima = p.orologio.ora();
            let r = chiedi(
                &mut p,
                &format!(
                    r#"{{"cmd":"agisci","fotogramma":1,"azioni":[{{"tipo":"clic","x":1,"y":1}}]{aspetta}}}"#
                ),
            );
            assert_eq!(r["ok"], true, "{r}");
            assert_eq!(r["esiti"][0]["esito"], esito);
            assert_eq!(p.orologio.ora() - prima, Duration::from_millis(ms));
        }
        assert_eq!(mani.0.lock().unwrap().len(), 9);
        // Fra un'azione e l'altra si aspetta sempre: conta solo l'ultima.
        let r = chiedi(
            &mut p,
            r#"{"cmd":"agisci","fotogramma":1,"aspetta":false,"azioni":[
            {"tipo":"clic","x":1,"y":1},{"tipo":"clic","x":1,"y":1}]}"#,
        );
        let esiti = [&r["esiti"][0]["esito"], &r["esiti"][1]["esito"]];
        assert_eq!(esiti, ["nessun_cambiamento", "non_atteso"]);
        // Non si sa se lo schermo e' cambiato: l'elenco non vale piu'.
        assert!(schermo_cambiato(&Ok(r)));
        let righe = fs::read_to_string(c.join(RIGHE_DEL_REGISTRO)).unwrap();
        assert_eq!(righe.matches("non_atteso").count(), 2, "{righe}");
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn agisci_controlla_prima_e_si_ferma_se_la_zona_cambia() {
        let (mut p, c, mani) = con_fotogramma("agisci-zona");
        let r = chiedi(
            &mut p,
            r#"{"cmd":"agisci","fotogramma":1,"azioni":[{"tipo":"clic","x":1,"y":1},{"tipo":"clic","x":1280,"y":1}]}"#,
        );
        assert_eq!(
            (&r["errore"]["codice"], &r["indice"]),
            (&json!("fuori_immagine"), &json!(1))
        );
        let r = chiedi(
            &mut p,
            r#"{"cmd":"agisci","fotogramma":1,"azioni":[{"tipo":"tasto","nome":"VK_NIENTE"}]}"#,
        );
        assert_eq!(r["errore"]["codice"], "tasto_sconosciuto");
        let r = chiedi(&mut p, r#"{"cmd":"agisci","fotogramma":9,"azioni":[]}"#);
        assert_eq!(r["errore"]["codice"], "fotogramma_vecchio");
        assert!(mani.0.lock().unwrap().is_empty());
        // Si apre una finestra attorno al secondo punto: la prima azione si fa, la seconda no.
        let mut img = immagine(1920, 1080, 1);
        bianco(&mut img, 1400, 700, 100);
        p.occhi.arrivato(1, &img);
        let r = chiedi(
            &mut p,
            r#"{"cmd":"agisci","fotogramma":1,"azioni":[{"tipo":"clic","x":10,"y":10},{"tipo":"doppio","x":966,"y":500},{"tipo":"clic","x":10,"y":10}]}"#,
        );
        assert_eq!(
            (&r["errore"]["codice"], &r["indice"]),
            (&json!("zona_cambiata"), &json!(1)),
            "{r}"
        );
        assert_eq!(r["esiti"].as_array().unwrap().len(), 1);
        assert_eq!(r["ultimo_fotogramma"], 2);
        assert_eq!(mani.0.lock().unwrap().len(), 3);
        fs::remove_dir_all(&c).unwrap();
    }

    /// Mani che al primo clic fanno bloccare l'input dal PC, come un UAC.
    struct ManiCheBloccano(Arc<Occhi>, ManiFinte);

    impl Mani for ManiCheBloccano {
        fn mouse(&self, mask: i32, x: i32, y: i32) {
            self.1.mouse(mask, x, y);
            self.0.vista().input_bloccato = true;
        }
        fn tasto(&self, nome: &str, m: Modificatori) {
            self.1.tasto(nome, m);
        }
        fn testo(&self, testo: &str) {
            self.1.testo(testo);
        }
    }

    #[test]
    fn il_blocco_a_meta_ferma_le_azioni_dopo() {
        let (mut p, c, mani) = con_fotogramma("agisci-blocco-a-meta");
        p.mani = Box::new(ManiCheBloccano(p.occhi.clone(), mani.clone()));
        let r = chiedi(
            &mut p,
            r#"{"cmd":"agisci","fotogramma":1,"azioni":[{"tipo":"clic","x":10,"y":10},{"tipo":"scrivi","testo":"segreto"}]}"#,
        );
        assert_eq!(
            (&r["ok"], &r["errore"]["codice"], &r["indice"]),
            (&json!(false), &json!("input_bloccato"), &json!(1))
        );
        assert_eq!(r["esiti"].as_array().map(Vec::len), Some(1));
        // La seconda non e' partita: niente testo alle mani.
        assert!(mani
            .0
            .lock()
            .unwrap()
            .iter()
            .all(|a| a.starts_with("mouse")));
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn con_l_input_bloccato_agisci_non_fa_niente() {
        let (mut p, c, mani) = con_fotogramma("agisci-bloccato");
        assert_eq!(
            chiedi(&mut p, r#"{"cmd":"stato"}"#)["input_bloccato"],
            false
        );
        p.occhi.vista().input_bloccato = true;
        assert_eq!(chiedi(&mut p, r#"{"cmd":"stato"}"#)["input_bloccato"], true);
        let agisci = r#"{"cmd":"agisci","fotogramma":1,"azioni":[{"tipo":"clic","x":1,"y":1}]}"#;
        let r = chiedi(&mut p, agisci);
        assert_eq!(
            (&r["ok"], &r["errore"]["codice"]),
            (&json!(false), &json!("input_bloccato"))
        );
        assert!(mani.0.lock().unwrap().is_empty());
        p.occhi.vista().input_bloccato = false;
        assert_eq!(chiedi(&mut p, agisci)["ok"], true);
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn pausa_persona_e_riprendi() {
        let (mut p, c, mani) = con_fotogramma("agisci-pausa");
        let t0 = Instant::now();
        p.occhi.cursore(t0);
        p.occhi.cursore(t0 + Duration::from_secs(1));
        assert_eq!(chiedi(&mut p, r#"{"cmd":"stato"}"#)["pausa"], true);
        let agisci = r#"{"cmd":"agisci","fotogramma":1,"azioni":[{"tipo":"clic","x":1,"y":1}]}"#;
        assert_eq!(chiedi(&mut p, agisci)["errore"]["codice"], "pausa_persona");
        assert!(mani.0.lock().unwrap().is_empty());
        assert_eq!(chiedi(&mut p, r#"{"cmd":"riprendi"}"#)["ok"], true);
        let stato = chiedi(&mut p, r#"{"cmd":"stato"}"#);
        assert_eq!(
            (&stato["pausa"], &stato["ripreso_da"]),
            (&json!(false), &json!("pilota"))
        );
        assert_eq!(chiedi(&mut p, agisci)["ok"], true);
        let uscita = |p: &Pilota| p.occhi.da_fare(p.orologio.adesso()).0;
        assert_eq!(uscita(&p), [Messaggio::Pausa, Messaggio::Ripartito]);
        // Gia' ripartito: niente in chat.
        assert_eq!(chiedi(&mut p, r#"{"cmd":"riprendi"}"#)["ok"], true);
        assert!(uscita(&p).is_empty());
        fs::remove_dir_all(&c).unwrap();
    }

    /// La chat finta tiene i messaggi mandati.
    #[derive(Default)]
    struct ChatFinta(Mutex<Vec<String>>);

    impl Chat for ChatFinta {
        fn manda(&self, testo: &str) {
            self.0.lock().unwrap().push(testo.to_owned());
        }
    }

    /// Un giro del custode all'ora dell'orologio finto: i messaggi mandati.
    fn giro(p: &Pilota, chat: &ChatFinta, registro: &mut Registro) -> Vec<String> {
        custodisci(&p.occhi, p.orologio.adesso(), chat, registro);
        std::mem::take(&mut *chat.0.lock().unwrap())
    }

    const STATO: &str = r#"{"cmd":"stato"}"#;
    const CLIC: &str = r#"{"cmd":"agisci","fotogramma":1,"azioni":[{"tipo":"clic","x":1,"y":1}]}"#;

    fn pausa_nello_stato(p: &mut Pilota) -> [Value; 4] {
        let s = chiedi(p, STATO);
        ["pausa", "fermo", "ripresa_fra_ms", "ripreso_da"].map(|k| s[k].clone())
    }

    /// Le righe della pausa e della chat nel registro.
    fn righe_della_pausa(c: &Path) -> Vec<Value> {
        let righe = fs::read_to_string(c.join(RIGHE_DEL_REGISTRO)).unwrap();
        righe
            .lines()
            .map(|r| serde_json::from_str::<Value>(r).unwrap())
            .filter(|r| r.get("pausa").is_some() || r.get("chat").is_some())
            .map(|mut r| {
                r.as_object_mut().unwrap().remove("ora");
                r
            })
            .collect()
    }

    #[test]
    fn la_pausa_riparte_da_sola_dopo_il_conto() {
        let (mut p, c, mani) = con_fotogramma("pausa-conto");
        let (chat, mut gemello) = (ChatFinta::default(), p.registro.gemello().unwrap());
        p.occhi.cursore(p.orologio.adesso());
        p.orologio.dormi(Duration::from_secs(1));
        // Tre movimenti: un solo messaggio.
        for _ in 0..3 {
            p.occhi.cursore(p.orologio.adesso());
        }
        assert_eq!(giro(&p, &chat, &mut gemello), [CHAT_PAUSA]);
        // Un movimento dopo 6 s riporta il conto a 10 s.
        p.orologio.dormi(Duration::from_secs(6));
        p.occhi.cursore(p.orologio.adesso());
        assert!(giro(&p, &chat, &mut gemello).is_empty());
        let attesa = [json!(true), json!(false), json!(10_000), Value::Null];
        assert_eq!(pausa_nello_stato(&mut p), attesa);
        assert_eq!(chiedi(&mut p, CLIC)["errore"]["codice"], "pausa_persona");
        p.orologio.dormi(CONTO_PAUSA - Duration::from_millis(1));
        assert!(giro(&p, &chat, &mut gemello).is_empty());
        // A conto finito riparte senza che il pilota chieda niente.
        p.orologio.dormi(Duration::from_millis(1));
        assert_eq!(giro(&p, &chat, &mut gemello), [CHAT_RIPARTITO]);
        let ripreso = [json!(false), json!(false), Value::Null, json!("conto")];
        assert_eq!(pausa_nello_stato(&mut p), ripreso);
        assert!(mani.0.lock().unwrap().is_empty());
        assert_eq!(chiedi(&mut p, CLIC)["ok"], true);
        assert_eq!(
            righe_della_pausa(&c),
            [
                json!({"pausa": "entrata", "messaggio": "pausa"}),
                json!({"pausa": "ripresa", "da": "conto", "rinvii": 3, "messaggio": "ripartito"}),
            ]
        );
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn la_persona_ferma_e_fa_ripartire_dalla_chat() {
        let (mut p, c, _) = con_fotogramma("pausa-chat");
        let (chat, mut gemello) = (ChatFinta::default(), p.registro.gemello().unwrap());
        let mut scrive = |p: &Pilota, testo: &str| {
            p.occhi.chat(testo, p.orologio.adesso());
            giro(p, &chat, &mut gemello)
        };
        // Fermo anche fuori dalla pausa; ripetuto non manda niente.
        assert_eq!(scrive(&p, " Stop "), [CHAT_FERMO]);
        assert!(scrive(&p, "FERMO").is_empty());
        assert!(scrive(&p, "■").is_empty());
        let fermo = [json!(true), json!(true), Value::Null, Value::Null];
        assert_eq!(pausa_nello_stato(&mut p), fermo);
        assert_eq!(chiedi(&mut p, CLIC)["errore"]["codice"], "fermo_persona");
        let r = chiedi(&mut p, r#"{"cmd":"riprendi"}"#);
        assert_eq!(r["errore"]["codice"], "fermo_persona");
        // Ne' il mouse ne' il tempo lo fanno ripartire; gli altri messaggi si ignorano.
        p.occhi.cursore(p.orologio.adesso());
        p.occhi.cursore(p.orologio.adesso());
        p.orologio.dormi(Duration::from_secs(60));
        assert!(scrive(&p, "Sono Mario Rossi, 333 1234567").is_empty());
        assert_eq!(pausa_nello_stato(&mut p), fermo);
        for riparti in ["  Continua", "▶", "PLAY "] {
            assert_eq!(scrive(&p, riparti), [CHAT_RIPARTITO]);
            let ripreso = [json!(false), json!(false), Value::Null, json!("persona")];
            assert_eq!(pausa_nello_stato(&mut p), ripreso);
            assert!(scrive(&p, riparti).is_empty());
            assert_eq!(scrive(&p, "stop"), [CHAT_FERMO]);
        }
        // Continua toglie anche la pausa col conto.
        assert_eq!(scrive(&p, "continua"), [CHAT_RIPARTITO]);
        p.occhi.cursore(p.orologio.adesso());
        assert_eq!(scrive(&p, "continua"), [CHAT_PAUSA, CHAT_RIPARTITO]);
        let righe = fs::read_to_string(c.join(RIGHE_DEL_REGISTRO)).unwrap();
        for testo in ["Mario", "333", "Continua", "PLAY", "■", "▶"] {
            assert!(!righe.contains(testo), "{testo} nel registro");
        }
        let righe = righe_della_pausa(&c);
        assert_eq!(righe[0], json!({"chat": "fermo"}));
        assert_eq!(righe[1], json!({"pausa": "fermo", "messaggio": "fermo"}));
        assert!(righe.contains(&json!({"chat": "altro"})));
        let ripresa =
            json!({"pausa": "ripresa", "da": "persona", "rinvii": 0, "messaggio": "ripartito"});
        assert!(righe.contains(&ripresa));
        fs::remove_dir_all(&c).unwrap();
    }

    /// Il PC finto dell'elenco: se lo dichiara, le richieste viste, le
    /// risposte da dare in ordine e quelle gia' arrivate prima della
    /// richiesta (che `svuota` butta).
    #[derive(Clone, Default)]
    struct ElenchiFinti(
        Arc<Mutex<(bool, Vec<u64>, std::collections::VecDeque<Vec<u8>>)>>,
        Arc<Mutex<Vec<Vec<u8>>>>,
    );

    impl Elenchi for ElenchiFinti {
        fn chiedi(&self, n: u64) -> bool {
            let mut s = self.0.lock().unwrap();
            s.1.push(n);
            s.0
        }
        fn risposta(&self, _: Duration) -> Option<Vec<u8>> {
            let mut prima = self.1.lock().unwrap();
            if !prima.is_empty() {
                return Some(prima.remove(0));
            }
            self.0.lock().unwrap().2.pop_front()
        }
        fn svuota(&self) {
            self.1.lock().unwrap().clear();
        }
    }

    impl ElenchiFinti {
        fn con(p: &mut Pilota, risposte: Vec<Vec<u8>>) -> Self {
            let f = Self::default();
            *f.0.lock().unwrap() = (true, Vec::new(), risposte.into());
            p.elenchi = Box::new(f.clone());
            f
        }
    }

    /// L'elenco del PC per la richiesta `n` (il fotogramma e' il secondo
    /// monitor, x da 1920): OK, Annulla disabilitato, la password, un testo
    /// sul primo monitor.
    fn elenco_del_pc(n: u64) -> Vec<u8> {
        json!({"v": 1, "n": n, "finestra": {"titolo": "Accesso", "processo": "app.exe"}, "tagliato": false, "elementi": [
            {"i": 1, "padre": 0, "tipo": "pulsante", "nome": "OK", "r": [2020, 200, 200, 50], "abilitato": true, "focus": false},
            {"i": 2, "padre": 0, "tipo": "pulsante", "nome": "Annulla", "r": [2300, 200, 200, 50], "abilitato": false, "focus": false},
            {"i": 3, "padre": 0, "tipo": "campo", "nome": "Password", "r": [2020, 400, 400, 30], "abilitato": true, "focus": true, "valore": "Segreta!123", "password": true},
            {"i": 4, "padre": 0, "tipo": "testo", "nome": "Altro monitor", "r": [100, 100, 50, 20], "abilitato": true, "focus": false}
        ]})
        .to_string()
        .into_bytes()
    }

    fn agisci_su(p: &mut Pilota, fotogramma: u64, azione: &str) -> Value {
        chiedi(
            p,
            &format!(r#"{{"cmd":"agisci","fotogramma":{fotogramma},"azioni":[{azione}]}}"#),
        )
    }

    #[test]
    fn elementi_e_clic_su_un_elemento() {
        let (mut p, c, mani) = con_fotogramma("elementi");
        // Prima una risposta in ritardo a una richiesta vecchia: si scarta.
        let pc = ElenchiFinti::con(&mut p, vec![elenco_del_pc(0), elenco_del_pc(1)]);
        let r = chiedi(&mut p, r#"{"cmd":"elementi"}"#);
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(pc.0.lock().unwrap().1, [1]);
        assert_eq!(
            (&r["fotogramma"], &r["tagliato"]),
            (&json!(1), &json!(false))
        );
        assert_eq!(r["finestra"]["processo"], "app.exe");
        let el = r["elementi"].as_array().unwrap();
        assert_eq!(el.len(), 4);
        assert_eq!(el[0]["r_img"], json!([66, 133, 134, 34]));
        assert!(el[3].get("r_img").is_none());
        assert_eq!(
            (&el[2]["password"], el[2].get("valore")),
            (&json!(true), None)
        );
        assert!(!r.to_string().contains("Segreta"));
        // Il registro: il file dell'elenco e la riga, senza la password.
        let file = PathBuf::from(r["file"].as_str().unwrap());
        assert_eq!(modo(&file), 0o600);
        let salvato: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(salvato["elementi"], r["elementi"]);
        let righe = fs::read_to_string(c.join(RIGHE_DEL_REGISTRO)).unwrap();
        for testo in [&righe, &fs::read_to_string(&file).unwrap()] {
            assert!(!testo.contains("Segreta"), "{testo}");
        }
        let riga: Value = serde_json::from_str(righe.lines().last().unwrap()).unwrap();
        assert_eq!(
            [
                &riga["comando"],
                &riga["fotogramma"],
                &riga["elementi"],
                &riga["tagliato"],
                &riga["finestra"]["titolo"]
            ],
            [
                &json!("elementi"),
                &json!(1),
                &json!(4),
                &json!(false),
                &json!("Accesso")
            ]
        );
        // Il clic nel centro dell'elemento 1: (2120, 225) sul PC.
        let r = agisci_su(&mut p, 1, r#"{"tipo":"clic","elemento":1}"#);
        assert_eq!(r["ok"], true, "{r}");
        let sinistro = MOUSE_BUTTON_LEFT << 3;
        assert_eq!(
            *mani.0.lock().unwrap(),
            [
                format!("mouse {MOUSE_TYPE_MOVE} 2120 225"),
                format!("mouse {} 2120 225", MOUSE_TYPE_DOWN | sinistro),
                format!("mouse {} 2120 225", MOUSE_TYPE_UP | sinistro),
            ]
        );
        // Errori chiari e nessuna azione, nemmeno la prima che andrebbe bene.
        for (azione, codice) in [
            (r#"{"tipo":"clic","elemento":2}"#, "elemento_disabilitato"),
            (r#"{"tipo":"doppio","elemento":4}"#, "fuori_monitor"),
            (r#"{"tipo":"destro","elemento":9}"#, "elemento_sconosciuto"),
            (r#"{"tipo":"clic","elemento":0}"#, "elemento_sconosciuto"),
            (
                r#"{"tipo":"clic","x":1,"y":1,"elemento":1}"#,
                "azione_non_valida",
            ),
            (r#"{"tipo":"clic","x":1}"#, "azione_non_valida"),
            (
                r#"{"tipo":"rotella","elemento":2,"verso":"su","passi":1}"#,
                "elemento_disabilitato",
            ),
        ] {
            let r = agisci_su(
                &mut p,
                1,
                &format!(r#"{{"tipo":"clic","elemento":1}},{azione}"#),
            );
            assert_eq!(
                (&r["errore"]["codice"], &r["indice"]),
                (&json!(codice), &json!(1)),
                "{azione}"
            );
        }
        assert_eq!(mani.0.lock().unwrap().len(), 3);
        let r = agisci_su(
            &mut p,
            1,
            r#"{"tipo":"rotella","elemento":3,"verso":"giu","passi":1}"#,
        );
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(
            mani.0.lock().unwrap()[3],
            format!("mouse {MOUSE_TYPE_MOVE} 2220 415")
        );
        // Un altro fotogramma: l'elenco va col suo.
        p.occhi.arrivato(1, &immagine(1920, 1080, 1));
        assert_eq!(p.occhi.consegna().unwrap().numero, 2);
        let r = agisci_su(&mut p, 2, r#"{"tipo":"clic","elemento":1}"#);
        assert_eq!(r["errore"]["codice"], "fotogramma_diverso");
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn l_elenco_invecchia_quando_lo_schermo_cambia() {
        let (mut p, c, mani) = con_fotogramma("elenco-vecchio");
        ElenchiFinti::con(&mut p, vec![elenco_del_pc(1)]);
        assert_eq!(chiedi(&mut p, r#"{"cmd":"elementi"}"#)["ok"], true);
        // Si apre una finestra sopra OK (pixel vero 200, 225): la zona cambia.
        let mut img = immagine(1920, 1080, 1);
        bianco(&mut img, 150, 180, 100);
        p.occhi.arrivato(1, &img);
        let r = agisci_su(&mut p, 1, r#"{"tipo":"clic","elemento":1}"#);
        assert_eq!(r["errore"]["codice"], "zona_cambiata", "{r}");
        let r = agisci_su(&mut p, 1, r#"{"tipo":"clic","elemento":1}"#);
        assert_eq!(r["errore"]["codice"], "elenco_vecchio", "{r}");
        assert!(mani.0.lock().unwrap().is_empty());
        // Le coordinate restano buone.
        assert_eq!(
            agisci_su(&mut p, 1, r#"{"tipo":"clic","x":1,"y":1}"#)["ok"],
            true
        );
        // Un esito con un cambiamento invecchia l'elenco, nessun_cambiamento no.
        let esiti = |e: &str| Ok(json!({"esiti": [{"esito": "nessun_cambiamento"}, {"esito": e}]}));
        assert!(schermo_cambiato(&esiti("quiete")));
        assert!(schermo_cambiato(&esiti("tetto")));
        assert!(!schermo_cambiato(&esiti("nessun_cambiamento")));
        let fermo = errore("pausa_persona", "").con(json!({"esiti": [{"esito": "quiete"}]}));
        assert!(schermo_cambiato(&Err(fermo)));
        assert!(!schermo_cambiato(&Err(errore("pausa_persona", ""))));
        fs::remove_dir_all(&c).unwrap();
    }

    /// Mani che, al rilascio di un tasto del mouse, fanno arrivare un
    /// fotogramma diverso: lo schermo cambia dopo l'azione.
    struct ManiCheCambiano(Arc<Occhi>);

    impl Mani for ManiCheCambiano {
        fn mouse(&self, mask: i32, _: i32, _: i32) {
            if mask & MOUSE_TYPE_UP != 0 {
                let mut img = immagine(1920, 1080, 1);
                bianco(&mut img, 0, 0, 1000);
                self.0.arrivato(1, &img);
            }
        }
        fn tasto(&self, _: &str, _: Modificatori) {}
        fn testo(&self, _: &str) {}
    }

    #[test]
    fn l_elenco_invecchia_anche_se_il_registro_fallisce_dopo_l_azione() {
        let (mut p, c, _) = con_fotogramma("elenco-registro");
        ElenchiFinti::con(&mut p, vec![elenco_del_pc(1)]);
        assert_eq!(chiedi(&mut p, r#"{"cmd":"elementi"}"#)["ok"], true);
        p.mani = Box::new(ManiCheCambiano(p.occhi.clone()));
        // Il registro diventa di sola lettura: ogni riga fallisce.
        let righe = c.join(RIGHE_DEL_REGISTRO);
        p.registro.righe = File::open(&righe).unwrap();
        let r = agisci_su(&mut p, 1, r#"{"tipo":"clic","elemento":1}"#);
        // Il clic e' fatto e lo schermo e' cambiato, poi il registro fallisce.
        assert_eq!(r["errore"]["codice"], "registro", "{r}");
        p.registro.righe = OpenOptions::new().append(true).open(&righe).unwrap();
        let r = agisci_su(&mut p, 1, r#"{"tipo":"clic","elemento":1}"#);
        assert_eq!(r["errore"]["codice"], "elenco_vecchio", "{r}");
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn elementi_errori_del_pc_e_risposte_non_valide() {
        let (mut p, _, c, _) = pilota("elementi-errori");
        assert_eq!(
            chiedi(&mut p, r#"{"cmd":"elementi"}"#)["errore"]["codice"],
            "nessun_fotogramma"
        );
        p.occhi.arrivato(0, &immagine(640, 480, 1));
        assert_eq!(p.occhi.consegna().unwrap().numero, 1);
        assert_eq!(
            chiedi(&mut p, r#"{"cmd":"elementi"}"#)["errore"]["codice"],
            "non_disponibile"
        );
        let errore_pc =
            |n: u64, codice: &str| format!(r#"{{"v":1,"n":{n},"errore":"{codice}"}}"#).into_bytes();
        let n = p.richieste_elenco + 1;
        let casi: Vec<(Vec<Vec<u8>>, &str)> = vec![
            (vec![], "tempo_scaduto"),
            // Solo risposte con un altro n.
            (
                vec![elenco_del_pc(n - 1), elenco_del_pc(n + 7)],
                "tempo_scaduto",
            ),
            (vec![b"non json".to_vec()], "risposta_non_valida"),
            (
                vec![vec![b' '; elementi::MASSIMO_JSON + 1]],
                "risposta_non_valida",
            ),
            (
                vec![errore_pc(n + 4, "schermo_bloccato")],
                "schermo_bloccato",
            ),
            (vec![errore_pc(n + 5, "tempo_scaduto")], "tempo_scaduto"),
            (vec![errore_pc(n + 6, "boh")], "errore_pc"),
        ];
        for (risposte, codice) in casi {
            ElenchiFinti::con(&mut p, risposte);
            let r = chiedi(&mut p, r#"{"cmd":"elementi"}"#);
            assert_eq!(r["errore"]["codice"], codice, "{r}");
        }
        // Una risposta malformata arrivata in ritardo, prima della richiesta
        // nuova, si butta: la nuova riceve la sua.
        let n = p.richieste_elenco + 1;
        let pc = ElenchiFinti::con(&mut p, vec![elenco_del_pc(n)]);
        pc.1.lock().unwrap().push(b"tardiva e malformata".to_vec());
        assert_eq!(chiedi(&mut p, r#"{"cmd":"elementi"}"#)["ok"], true);
        assert!(pc.1.lock().unwrap().is_empty());
        // Dopo un elementi fallito non c'e' elenco.
        ElenchiFinti::con(&mut p, vec![]);
        assert_eq!(
            chiedi(&mut p, r#"{"cmd":"elementi"}"#)["errore"]["codice"],
            "tempo_scaduto"
        );
        let r = agisci_su(&mut p, 1, r#"{"tipo":"clic","elemento":1}"#);
        assert_eq!(r["errore"]["codice"], "nessun_elenco");
        fs::remove_dir_all(&c).unwrap();
    }

    #[test]
    fn un_segnale_prima_della_sessione_toglie_il_socket() {
        let c = cartella("segnale");
        let p = c.join("s.sock");
        let _ascolto = crea_socket(&p).unwrap();
        let fine: Fine = Arc::default();
        let (tx, rx) = std::sync::mpsc::channel();
        // Con la sessione: la fine va al ciclo, il socket lo toglie l'uscita.
        *fine.lock().unwrap() = Some(tx);
        assert!(dopo_il_segnale(&fine, &p));
        assert!(matches!(rx.try_recv(), Ok(Evento::FineInput)));
        assert!(p.symlink_metadata().is_ok());
        // Prima della sessione (login all'API): il socket si toglie subito.
        *fine.lock().unwrap() = None;
        assert!(!dopo_il_segnale(&fine, &p));
        assert!(p.symlink_metadata().is_err());
        fs::remove_dir_all(&c).unwrap();
    }
}
