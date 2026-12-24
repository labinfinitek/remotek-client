//! `schermo <ID>` (ADR-0039): gli "occhi e mani" del pilota, l'agente che
//! lavora sullo schermo di un PC come una persona. Una sessione di controllo
//! (`DEFAULT_CONN`) col lasciapassare di schermo nel login (fase B): il PC sa
//! che e' l'agente, lo dice al cliente e chiude alla fine della durata
//! (src/remotek/schermo.rs). Un PC che non lo dichiara ignora il
//! lasciapassare e la sessione e' quella della fase A, accettata dal cliente
//! come per un tecnico. Il pilota parla col CLI da un socket Unix (`pilota`).
//! In fase B il PC dice quando scarta mouse e tastiera (schermata di blocco,
//! desktop sicuro): `agisci` risponde `input_bloccato` senza fare niente.
//!
//! Qui la parte che non dipende dal sistema: i fotogrammi che arrivano dal
//! thread del video, la riduzione per il pilota e il ritaglio.

#[cfg(unix)]
mod elenco;
#[cfg(unix)]
pub(super) mod pilota;

use hbb_common::chrono::{DateTime, SecondsFormat, Utc};
use hbb_common::message_proto::DisplayInfo;
use image::{imageops::FilterType, Rgb, RgbImage};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Il lato lungo dell'immagine che il pilota guarda (mai ingrandita).
pub(super) const LATO_OSSERVA: u32 = 1280;
/// I fotogrammi consegnati con osserva che restano in memoria per zoom (e
/// agisci): pochi, perche' un 1920x1080 sono 8 MB.
pub(super) const TENUTI: usize = 4;
/// Il lato lungo della miniatura in grigio dei confronti.
pub(super) const LATO_MINIATURA: usize = 160;
/// Campioni per lato di ogni cella della miniatura: 4x4 letture, non tutta.
const CAMPIONI_CELLA: usize = 4;
/// Il thread del video calcola una miniatura al massimo ogni tanto.
pub(super) const OGNI_MINIATURA: Duration = Duration::from_millis(40);
/// Un grigio (0-255) che cambia piu' di cosi' conta come cambiato.
pub(super) const SOGLIA_GRIGIO: u8 = 16;
/// Due miniature differiscono se cambiano almeno tante celle (un cursore
/// di testo che lampeggia ne tocca di solito una).
pub(super) const SOGLIA_CELLE: usize = 2;
/// Il lato della zona attorno al punto di un'azione col mouse, pixel veri.
pub(super) const LATO_ZONA: usize = 32;
/// La zona e' cambiata se cambia piu' di questa frazione dei suoi pixel.
pub(super) const SOGLIA_ZONA: f64 = 0.05;
/// Il PC non manda la posizione del cursore alla connessione che ha mosso il
/// mouse negli ultimi 300 ms (`run_pos`, src/server/input_service.rs).
pub(super) const ESCLUSIONE_PC: Duration = Duration::from_millis(300);
/// Il margine per la rete fra il nostro input e la posizione del PC.
pub(super) const MARGINE_PAUSA: Duration = Duration::from_millis(200);
/// La pausa finisce da sola se la persona non tocca il mouse per tanto:
/// ogni suo movimento lo riporta all'inizio.
pub(super) const CONTO_PAUSA: Duration = Duration::from_secs(10);
/// I messaggi del CLI nella chat della sessione (la persona al PC li legge).
pub(super) const CHAT_PAUSA: &str = "⏸ Agente in pausa: hai mosso il mouse. Riparto da solo fra 10 s se non lo tocchi. Scrivi continua per ripartire subito, stop per tenerlo fermo.";
pub(super) const CHAT_RIPARTITO: &str = "▶ Ripartito";
pub(super) const CHAT_FERMO: &str = "■ Fermo: scrivi continua per ripartire";
/// I messaggi della persona (senza maiuscole e spazi ai lati) che fanno
/// ripartire subito e che tengono fermo l'agente.
const CHAT_RIPARTI: [&str; 3] = ["continua", "▶", "play"];
const CHAT_STOP: [&str; 3] = ["stop", "fermo", "■"];
/// Dopo un'azione: entro quanto deve cambiare qualcosa...
pub(super) const ENTRO: Duration = Duration::from_secs(1);
/// ...quanto deve restare fermo dopo il cambiamento...
pub(super) const QUIETE: Duration = Duration::from_millis(300);
/// ...e quando si smette di aspettare.
pub(super) const TETTO: Duration = Duration::from_millis(3500);

/// L'ordine dei byte di un pixel nel fotogramma decodificato
/// (`scrap::ImageFormat`, con i nomi di libyuv).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ordine {
    /// `ABGR` di libyuv: R, G, B, A in memoria (client Flutter).
    Rgba,
    /// `ARGB` di libyuv: B, G, R, A in memoria.
    Bgra,
    /// `Raw` di libyuv: R, G, B.
    Rgb,
}

impl Ordine {
    fn byte(self) -> usize {
        match self {
            Ordine::Rgb => 3,
            Ordine::Rgba | Ordine::Bgra => 4,
        }
    }
}

/// Un fotogramma decodificato, copiato cosi' com'e' dal thread del video: la
/// conversione si fa solo quando il pilota lo chiede.
pub(super) struct Fotogramma {
    /// Cresce a ogni fotogramma arrivato.
    pub(super) numero: u64,
    pub(super) arrivo: DateTime<Utc>,
    pub(super) monitor: usize,
    pub(super) w: usize,
    pub(super) h: usize,
    riga: usize,
    ordine: Ordine,
    dati: Vec<u8>,
}

impl Fotogramma {
    /// `None` se le misure non tornano (righe allineate come in
    /// `scrap::TraitPixelBuffer::get_bytes_per_row`).
    pub(super) fn da_immagine(numero: u64, monitor: usize, img: &scrap::ImageRgb) -> Option<Self> {
        let mut f = Self {
            numero,
            arrivo: Utc::now(),
            monitor,
            w: 0,
            h: 0,
            riga: 0,
            ordine: Ordine::Rgba,
            dati: Vec::new(),
        };
        f.copia(numero, monitor, img).then_some(f)
    }

    /// Copia `img` riusando la memoria; `false` (e niente copiato) se le
    /// misure non tornano.
    pub(super) fn copia(&mut self, numero: u64, monitor: usize, img: &scrap::ImageRgb) -> bool {
        let ordine = match img.fmt() {
            scrap::ImageFormat::ABGR => Ordine::Rgba,
            scrap::ImageFormat::ARGB => Ordine::Bgra,
            scrap::ImageFormat::Raw => Ordine::Rgb,
        };
        let allineamento = img.align().max(1);
        let riga = (img.w * ordine.byte() + allineamento - 1) / allineamento * allineamento;
        let serve = riga.checked_mul(img.h);
        if img.w == 0 || img.h == 0 || serve.map_or(true, |n| img.raw.len() < n) {
            return false;
        }
        self.dati.clear();
        self.dati.extend_from_slice(&img.raw[..riga * img.h]);
        self.numero = numero;
        self.arrivo = Utc::now();
        self.monitor = monitor;
        (self.w, self.h, self.riga, self.ordine) = (img.w, img.h, riga, ordine);
        true
    }

    /// Il pixel (x, y) in RGB; dentro l'immagine.
    pub(super) fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        let i = y * self.riga + x * self.ordine.byte();
        let p = &self.dati[i..i + 3];
        match self.ordine {
            Ordine::Rgba | Ordine::Rgb => [p[0], p[1], p[2]],
            Ordine::Bgra => [p[2], p[1], p[0]],
        }
    }

    /// Il rettangolo in pixel veri, gia' dentro l'immagine.
    pub(super) fn ritaglio(&self, r: Rettangolo) -> RgbImage {
        RgbImage::from_fn(r.w, r.h, |x, y| {
            Rgb(self.pixel((r.x + x) as usize, (r.y + y) as usize))
        })
    }

    /// Tutto il fotogramma ridotto al lato lungo di `LATO_OSSERVA`.
    pub(super) fn ridotto(&self) -> RgbImage {
        let intero = self.ritaglio(Rettangolo {
            x: 0,
            y: 0,
            w: self.w as u32,
            h: self.h as u32,
        });
        let (w, h) = misure_ridotte(self.w as u32, self.h as u32);
        if (w, h) == intero.dimensions() {
            return intero;
        }
        image::imageops::resize(&intero, w, h, FilterType::Triangle)
    }

    /// La miniatura in grigio: lato lungo `LATO_MINIATURA` (mai piu' grande
    /// del fotogramma), ogni cella la media di `CAMPIONI_CELLA`^2 pixel.
    pub(super) fn miniatura(&self) -> Miniatura {
        let lato = self.w.max(self.h);
        let m = LATO_MINIATURA.min(lato);
        let (w, h) = ((self.w * m / lato).max(1), (self.h * m / lato).max(1));
        let mut grigi = Vec::with_capacity(w * h);
        let campione = |i: usize, k: usize, celle: usize, vero: usize| {
            (i * vero + (2 * k + 1) * vero / (2 * CAMPIONI_CELLA)) / celle
        };
        for cy in 0..h {
            for cx in 0..w {
                let mut somma = 0u32;
                for ky in 0..CAMPIONI_CELLA {
                    for kx in 0..CAMPIONI_CELLA {
                        let x = campione(cx, kx, w, self.w).min(self.w - 1);
                        let y = campione(cy, ky, h, self.h).min(self.h - 1);
                        somma += u32::from(grigio(self.pixel(x, y)));
                    }
                }
                grigi.push((somma / (CAMPIONI_CELLA * CAMPIONI_CELLA) as u32) as u8);
            }
        }
        Miniatura {
            numero: self.numero,
            w,
            h,
            grigi,
        }
    }

    pub(super) fn ora_di_arrivo(&self) -> String {
        self.arrivo.to_rfc3339_opts(SecondsFormat::Millis, true)
    }
}

fn grigio([r, g, b]: [u8; 3]) -> u8 {
    ((u32::from(r) * 77 + u32::from(g) * 150 + u32::from(b) * 29) >> 8) as u8
}

fn diverso(a: u8, b: u8) -> bool {
    a.abs_diff(b) > SOGLIA_GRIGIO
}

/// Un fotogramma in piccolo e in grigio, per i confronti.
#[derive(Debug, PartialEq)]
pub(super) struct Miniatura {
    pub(super) numero: u64,
    w: usize,
    h: usize,
    grigi: Vec<u8>,
}

impl Miniatura {
    /// Oltre la soglia, mai byte per byte.
    pub(super) fn differisce(&self, altra: &Miniatura) -> bool {
        if (self.w, self.h) != (altra.w, altra.h) {
            return true;
        }
        let celle = self
            .grigi
            .iter()
            .zip(&altra.grigi)
            .filter(|(a, b)| diverso(**a, **b))
            .count();
        celle >= SOGLIA_CELLE
    }
}

/// La zona `LATO_ZONA` attorno al pixel vero (x, y) e' cambiata fra `prima`
/// (il fotogramma che il pilota ha guardato) e `dopo` (l'ultimo arrivato).
pub(super) fn zona_cambiata(prima: &Fotogramma, dopo: &Fotogramma, x: usize, y: usize) -> bool {
    if (prima.w, prima.h, prima.monitor) != (dopo.w, dopo.h, dopo.monitor) {
        return true;
    }
    let lato = |c: usize, n: usize| {
        let inizio = c
            .saturating_sub(LATO_ZONA / 2)
            .min(n.saturating_sub(LATO_ZONA));
        inizio..(inizio + LATO_ZONA).min(n)
    };
    let (xs, ys) = (lato(x, prima.w), lato(y, prima.h));
    let totale = xs.len() * ys.len();
    let cambiati = ys
        .flat_map(|y| xs.clone().map(move |x| (x, y)))
        .filter(|(x, y)| diverso(grigio(prima.pixel(*x, *y)), grigio(dopo.pixel(*x, *y))))
        .count();
    cambiati as f64 > totale as f64 * SOGLIA_ZONA
}

/// Come e' finita l'attesa dopo un'azione.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Esito {
    /// Cambiato entro `ENTRO`, poi fermo per `QUIETE`.
    Quiete,
    NessunCambiamento,
    /// Ancora in movimento dopo `TETTO`.
    Tetto,
    /// Il pilota ha chiesto di non aspettare.
    NonAtteso,
}

impl Esito {
    pub(super) fn nome(self) -> &'static str {
        match self {
            Esito::Quiete => "quiete",
            Esito::NessunCambiamento => "nessun_cambiamento",
            Esito::Tetto => "tetto",
            Esito::NonAtteso => "non_atteso",
        }
    }
}

/// L'attesa dopo un'azione, su un orologio qualunque (i test ne usano uno
/// finto): a ogni `passo` la miniatura piu' recente.
pub(super) struct Attesa {
    inizio: Duration,
    precedente: Option<Arc<Miniatura>>,
    cambiato: Option<Duration>,
    mosso: Duration,
}

impl Attesa {
    /// `riferimento`: la miniatura di prima dell'azione.
    pub(super) fn nuova(inizio: Duration, riferimento: Option<Arc<Miniatura>>) -> Self {
        Self {
            inizio,
            precedente: riferimento,
            cambiato: None,
            mosso: inizio,
        }
    }

    pub(super) fn passo(
        &mut self,
        ora: Duration,
        attuale: Option<Arc<Miniatura>>,
    ) -> Option<Esito> {
        if let Some(m) = attuale {
            let (nuova, cambia) = match &self.precedente {
                Some(p) => (p.numero != m.numero, m.differisce(p)),
                None => (true, true),
            };
            if nuova {
                if cambia {
                    self.cambiato.get_or_insert(ora);
                    self.mosso = ora;
                }
                self.precedente = Some(m);
            }
        }
        let trascorso = ora.saturating_sub(self.inizio);
        match self.cambiato {
            None if trascorso >= ENTRO => Some(Esito::NessunCambiamento),
            Some(_) if ora.saturating_sub(self.mosso) >= QUIETE => Some(Esito::Quiete),
            Some(_) if trascorso >= TETTO => Some(Esito::Tetto),
            _ => None,
        }
    }

    /// Dopo quanto dall'azione e' cambiato qualcosa.
    pub(super) fn cambiato_dopo(&self) -> Option<Duration> {
        self.cambiato.map(|c| c.saturating_sub(self.inizio))
    }
}

/// Una posizione del cursore del PC che non e' lo snapshot iniziale vuol
/// dire una persona (o un programma) al mouse se il CLI non ha mandato input
/// da piu' di `ESCLUSIONE_PC` + `MARGINE_PAUSA`.
pub(super) fn persona_al_mouse(ultimo_input: Option<Instant>, ora: Instant) -> bool {
    ultimo_input.map_or(true, |t| {
        ora.saturating_duration_since(t) > ESCLUSIONE_PC + MARGINE_PAUSA
    })
}

/// Un messaggio del CLI nella chat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Messaggio {
    Pausa,
    Ripartito,
    Fermo,
}

impl Messaggio {
    pub(super) fn testo(self) -> &'static str {
        match self {
            Messaggio::Pausa => CHAT_PAUSA,
            Messaggio::Ripartito => CHAT_RIPARTITO,
            Messaggio::Fermo => CHAT_FERMO,
        }
    }

    fn nome(self) -> &'static str {
        match self {
            Messaggio::Pausa => "pausa",
            Messaggio::Ripartito => "ripartito",
            Messaggio::Fermo => "fermo",
        }
    }
}

/// Cosa chiede un messaggio della persona: `riparti`, `fermo` o `altro`
/// (il nome che va nel registro: il testo mai, puo' avere dati personali).
pub(super) fn dalla_chat(testo: &str) -> &'static str {
    let t = testo.trim().to_lowercase();
    // "▶" dalla tastiera delle emoji arriva con il selettore di variante.
    let t = t.trim_end_matches('\u{fe0f}');
    if CHAT_RIPARTI.contains(&t) {
        "riparti"
    } else if CHAT_STOP.contains(&t) {
        "fermo"
    } else {
        "altro"
    }
}

/// Le opzioni della sessione che accenderebbero audio, appunti, file e
/// privacy (src/client.rs, `get_option_message`): spente. Quello che arriva
/// lo stesso si scarta (`io_loop` guarda `disable_*`, i metodi dei file del
/// `Gestore` sono vuoti).
pub(super) fn spegni_opzioni(lc: &mut crate::client::LoginConfigHandler) {
    let mut c = lc.load_config();
    opzioni_spente(&mut c);
    lc.save_config(c);
}

fn opzioni_spente(c: &mut hbb_common::config::PeerConfig) {
    c.disable_audio.v = true;
    c.disable_clipboard.v = true;
    c.sync_init_clipboard.v = false;
    c.enable_file_copy_paste.v = false;
    c.privacy_mode.v = false;
    c.view_only.v = false;
    // Acceso solo per la pausa: senza, il PC non manda i `CursorPosition`
    // (`NAME_POS`, src/server/connection.rs). La forma del cursore che arriva
    // con lui il `Gestore` la scarta.
    c.show_remote_cursor.v = true;
    c.follow_remote_cursor.v = false;
    c.follow_remote_window.v = false;
    c.lock_after_session_end.v = false;
}

/// La durata firmata del lasciapassare di schermo, in secondi. Si legge solo
/// il payload; la firma la verifica il PC.
pub(super) fn durata_del_lasciapassare(lasciapassare: &str) -> Option<u32> {
    use hbb_common::base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    let p: Value = lasciapassare
        .split_once('.')
        .and_then(|(p, _)| URL_SAFE_NO_PAD.decode(p).ok())
        .and_then(|p| serde_json::from_slice(&p).ok())?;
    (p["v"] == 2 && p["capacita"] == "schermo")
        .then(|| p["durata"].as_u64())
        .flatten()
        .and_then(|d| u32::try_from(d).ok())
}

/// Un rettangolo in pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rettangolo {
    pub(super) x: u32,
    pub(super) y: u32,
    pub(super) w: u32,
    pub(super) h: u32,
}

/// Le misure dell'immagine per il pilota: lato lungo al massimo
/// `LATO_OSSERVA`, proporzioni tenute, mai ingrandita.
pub(super) fn misure_ridotte(w: u32, h: u32) -> (u32, u32) {
    let lato = w.max(h);
    if lato <= LATO_OSSERVA {
        return (w, h);
    }
    let s = f64::from(LATO_OSSERVA) / f64::from(lato);
    let r = |n: u32| ((f64::from(n) * s).round() as u32).max(1);
    (r(w), r(h))
}

/// La scala dell'immagine ridotta (ridotta / vera, al massimo 1).
pub(super) fn scala(w: u32, h: u32) -> f64 {
    f64::from(misure_ridotte(w, h).0) / f64::from(w.max(1))
}

/// Un punto dell'immagine ridotta (`ridotta` pixel sul lato) nel pixel vero
/// (`vera` pixel) che contiene il suo centro; `None` fuori dall'immagine.
pub(super) fn al_vero(v: f64, ridotta: u32, vera: u32) -> Option<u32> {
    if !(0.0..f64::from(ridotta)).contains(&v) {
        return None;
    }
    let p = ((v.floor() + 0.5) * f64::from(vera) / f64::from(ridotta)).floor() as u32;
    Some(p.min(vera.saturating_sub(1)))
}

/// Un rettangolo dell'immagine ridotta in pixel veri, allargato al pixel
/// vero intero; `None` se vuoto o fuori dall'immagine.
pub(super) fn rettangolo_al_vero(
    (x, y, w, h): (f64, f64, f64, f64),
    (rw, rh): (u32, u32),
    (vw, vh): (u32, u32),
) -> Option<Rettangolo> {
    let lato = |inizio: f64, lungo: f64, ridotta: u32, vera: u32| -> Option<(u32, u32)> {
        let fine = inizio + lungo;
        if !(inizio >= 0.0 && lungo > 0.0 && fine <= f64::from(ridotta)) {
            return None;
        }
        let k = f64::from(vera) / f64::from(ridotta);
        let a = ((inizio * k).floor() as u32).min(vera.saturating_sub(1));
        let b = ((fine * k).ceil() as u32).clamp(a + 1, vera);
        Some((a, b - a))
    };
    let (x, w) = lato(x, w, rw, vw)?;
    let (y, h) = lato(y, h, rh, vh)?;
    Some(Rettangolo { x, y, w, h })
}

/// Un monitor del PC, da `PeerInfo` e `set_displays`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Monitor {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) w: i32,
    pub(super) h: i32,
}

/// Quello che il thread del video e `io_loop` scrivono e il pilota legge.
#[derive(Default)]
pub(super) struct Vista {
    pub(super) collegato: bool,
    /// `Some(true)` diretta, `Some(false)` dal relay.
    pub(super) diretta: Option<bool>,
    pub(super) monitor: Vec<Monitor>,
    /// Il numero dell'ultimo fotogramma arrivato (0: nessuno).
    pub(super) numero: u64,
    pub(super) ultimo: Option<Arc<Fotogramma>>,
    /// Gli ultimi fotogrammi consegnati al pilota, il piu' vecchio davanti.
    pub(super) tenuti: VecDeque<Arc<Fotogramma>>,
    /// L'ultima miniatura e quando l'ha calcolata il thread del video.
    miniatura: Option<Arc<Miniatura>>,
    calcolata: Option<Instant>,
    /// Una persona ha mosso il mouse (o scritto stop): `agisci` non fa
    /// niente fino alla ripresa.
    pub(super) pausa: bool,
    /// La persona ha scritto stop: pausa senza conto, fino a continua.
    pub(super) fermo: bool,
    /// Quando la pausa finisce da sola (con `pausa` e senza `fermo`).
    ripresa: Option<Instant>,
    pub(super) ripreso_da: Option<&'static str>,
    /// I movimenti che hanno riportato indietro il conto di questa pausa.
    rinvii: u32,
    /// Per la chat e per il registro: li manda il custode (`pilota`).
    uscita: Vec<Messaggio>,
    righe: Vec<Value>,
    /// Il primo `CursorPosition` (lo snapshot) e' arrivato.
    cursore_visto: bool,
    ultimo_input: Option<Instant>,
    /// La durata firmata del lasciapassare di schermo.
    pub(super) durata: Option<Duration>,
    /// Dopo il collegamento: il PC dichiara lo schermo dell'agente (fase B)
    /// o no (fase A).
    pub(super) fase_b: Option<bool>,
    /// In fase B, quando il PC chiude la sessione (dal collegamento).
    scadenza: Option<Instant>,
    /// Il PC scarta mouse e tastiera (schermata di blocco, prima
    /// dell'accesso, desktop sicuro): `remotek.schermo` dal PC.
    pub(super) input_bloccato: bool,
}

impl Vista {
    /// Il collegamento a `ora`: la fase e, in fase B, la scadenza.
    pub(super) fn collegata(&mut self, fase_b: bool, ora: Instant) {
        self.collegato = true;
        self.fase_b = Some(fase_b);
        self.scadenza = self.durata.filter(|_| fase_b).map(|d| ora + d);
    }

    /// "A" o "B", `None` prima del collegamento.
    pub(super) fn fase(&self) -> Option<&'static str> {
        self.fase_b.map(|b| if b { "B" } else { "A" })
    }

    /// I secondi che restano in fase B.
    pub(super) fn secondi_rimasti(&self, ora: Instant) -> Option<u64> {
        self.scadenza
            .map(|s| s.saturating_duration_since(ora).as_secs())
    }

    fn annuncia(&mut self, m: Messaggio, mut riga: Value) {
        riga["messaggio"] = m.nome().into();
        self.uscita.push(m);
        self.righe.push(riga);
    }

    /// Un movimento della persona: pausa col conto, o il conto da capo.
    fn persona_al_mouse(&mut self, ora: Instant) {
        if self.fermo {
            return;
        }
        if self.pausa {
            self.rinvii += 1;
        } else {
            self.pausa = true;
            self.annuncia(Messaggio::Pausa, json!({"pausa": "entrata"}));
        }
        self.ripresa = Some(ora + CONTO_PAUSA);
    }

    /// Fine della pausa (e del fermo): `da` e' `conto`, `persona` o `pilota`.
    pub(super) fn riprendi(&mut self, da: &'static str) {
        (self.pausa, self.fermo, self.ripresa) = (false, false, None);
        self.ripreso_da = Some(da);
        let rinvii = std::mem::take(&mut self.rinvii);
        let riga = json!({"pausa": "ripresa", "da": da, "rinvii": rinvii});
        self.annuncia(Messaggio::Ripartito, riga);
    }

    /// La pausa finita da sola se il conto e' arrivato a zero.
    pub(super) fn al_momento(&mut self, ora: Instant) {
        if self.pausa && !self.fermo && self.ripresa.is_some_and(|r| ora >= r) {
            self.riprendi("conto");
        }
    }

    /// Quanto manca alla ripresa da sola; `None` senza pausa o se fermo.
    pub(super) fn ripresa_fra(&self, ora: Instant) -> Option<Duration> {
        match self.ripresa {
            Some(r) if self.pausa && !self.fermo => Some(r.saturating_duration_since(ora)),
            _ => None,
        }
    }
}

/// Le risposte all'elenco degli elementi arrivate in coda dal PC, al
/// massimo tante: le piu' vecchie si buttano.
pub(super) const RISPOSTE_IN_CODA: usize = 4;

/// Le risposte del PC all'elenco degli elementi (`remotek.elementi`): le
/// mette il `Gestore`, le prende il pilota.
#[derive(Default)]
pub(super) struct Posta {
    /// La `PeerInfo` del PC dichiara l'elenco.
    dichiarato: AtomicBool,
    coda: Mutex<VecDeque<Vec<u8>>>,
    arrivo: Condvar,
}

impl Posta {
    fn coda(&self) -> MutexGuard<'_, VecDeque<Vec<u8>>> {
        self.coda.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn dichiara(&self, si: bool) {
        self.dichiarato.store(si, Ordering::SeqCst);
    }

    pub(super) fn dichiarato(&self) -> bool {
        self.dichiarato.load(Ordering::SeqCst)
    }

    /// Dal thread della sessione: una risposta arrivata.
    pub(super) fn arrivata(&self, contenuto: Vec<u8>) {
        let mut coda = self.coda();
        if coda.len() == RISPOSTE_IN_CODA {
            coda.pop_front();
        }
        coda.push_back(contenuto);
        self.arrivo.notify_all();
    }

    /// La prima risposta in coda, aspettando al massimo `entro`.
    pub(super) fn prendi(&self, entro: Duration) -> Option<Vec<u8>> {
        let coda = self.coda();
        let (mut coda, _) = self
            .arrivo
            .wait_timeout_while(coda, entro, |c| c.is_empty())
            .unwrap_or_else(PoisonError::into_inner);
        coda.pop_front()
    }

    /// Butta le risposte arrivate prima di una richiesta nuova.
    pub(super) fn svuota(&self) {
        self.coda().clear();
    }
}

/// Lo stato condiviso fra il `Gestore` della sessione e il pilota.
#[derive(Default)]
pub(super) struct Occhi {
    vista: Mutex<Vista>,
    pub(super) posta: Posta,
}

impl Occhi {
    pub(super) fn vista(&self) -> MutexGuard<'_, Vista> {
        // Un panic con la vista in mano non la lascia a meta': si continua.
        self.vista.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Dal thread del video (`on_rgba`): solo la copia, poi torna.
    pub(super) fn arrivato(&self, monitor: usize, img: &scrap::ImageRgb) {
        let mut v = self.vista();
        let numero = v.numero + 1;
        // La memoria dell'ultimo si riusa se il pilota non lo tiene.
        let copiato = match v.ultimo.as_mut().and_then(Arc::get_mut) {
            Some(f) => f.copia(numero, monitor, img),
            None => match Fotogramma::da_immagine(numero, monitor, img) {
                Some(f) => {
                    v.ultimo = Some(Arc::new(f));
                    true
                }
                None => false,
            },
        };
        if copiato {
            v.numero = numero;
            let ora = Instant::now();
            if v.calcolata
                .map_or(true, |t| ora.duration_since(t) >= OGNI_MINIATURA)
            {
                v.miniatura = v.ultimo.as_ref().map(|f| Arc::new(f.miniatura()));
                v.calcolata = Some(ora);
            }
        }
    }

    /// La miniatura dell'ultimo fotogramma: quella del thread del video, o
    /// calcolata qui se l'ultimo fotogramma e' arrivato fra due campioni.
    pub(super) fn miniatura(&self) -> Option<Arc<Miniatura>> {
        let ultimo = {
            let v = self.vista();
            match &v.miniatura {
                Some(m) if m.numero == v.numero => return Some(m.clone()),
                _ => v.ultimo.clone()?,
            }
        };
        let m = Arc::new(ultimo.miniatura());
        let mut v = self.vista();
        if v.numero == m.numero {
            v.miniatura = Some(m.clone());
        }
        Some(m)
    }

    /// Il CLI manda input al PC adesso.
    pub(super) fn input(&self, ora: Instant) {
        self.vista().ultimo_input = Some(ora);
    }

    /// Un `CursorPosition` del PC (`set_cursor_position`).
    pub(super) fn cursore(&self, ora: Instant) {
        let mut v = self.vista();
        if !v.cursore_visto {
            v.cursore_visto = true;
        } else if persona_al_mouse(v.ultimo_input, ora) {
            v.persona_al_mouse(ora);
        }
    }

    /// Un messaggio della persona nella chat (`new_message`).
    pub(super) fn chat(&self, testo: &str, ora: Instant) {
        let mut v = self.vista();
        v.al_momento(ora);
        let chiesto = dalla_chat(testo);
        v.righe.push(json!({"chat": chiesto}));
        match chiesto {
            "riparti" if v.pausa => v.riprendi("persona"),
            "fermo" if !v.fermo => {
                (v.pausa, v.fermo, v.ripresa) = (true, true, None);
                v.annuncia(Messaggio::Fermo, json!({"pausa": "fermo"}));
            }
            _ => {}
        }
    }

    /// Per il custode: la ripresa se il conto e' finito, poi i messaggi
    /// per la chat e le righe per il registro.
    pub(super) fn da_fare(&self, ora: Instant) -> (Vec<Messaggio>, Vec<Value>) {
        let mut v = self.vista();
        v.al_momento(ora);
        (std::mem::take(&mut v.uscita), std::mem::take(&mut v.righe))
    }

    pub(super) fn monitor(&self, displays: &[DisplayInfo]) {
        self.vista().monitor = displays
            .iter()
            .map(|d| Monitor {
                x: d.x,
                y: d.y,
                w: d.width,
                h: d.height,
            })
            .collect();
    }

    /// L'ultimo fotogramma, tenuto per zoom e agisci.
    pub(super) fn consegna(&self) -> Option<Arc<Fotogramma>> {
        let mut v = self.vista();
        let f = v.ultimo.clone()?;
        if !v.tenuti.iter().any(|t| t.numero == f.numero) {
            if v.tenuti.len() == TENUTI {
                v.tenuti.pop_front();
            }
            v.tenuti.push_back(f.clone());
        }
        Some(f)
    }

    /// Il fotogramma `numero`, se e' ancora tenuto.
    pub(super) fn tenuto(&self, numero: u64) -> Option<Arc<Fotogramma>> {
        self.vista()
            .tenuti
            .iter()
            .find(|t| t.numero == numero)
            .cloned()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Un'immagine `w`x`h` in BGRA (il CLI senza Flutter) con righe allineate
    /// ad `allineamento`; il pixel vale (x, y, x+y).
    pub(in crate::remotek::cli) fn immagine(
        w: usize,
        h: usize,
        allineamento: usize,
    ) -> scrap::ImageRgb {
        let mut img = scrap::ImageRgb::new(scrap::ImageFormat::ARGB, allineamento);
        let riga = (w * 4 + allineamento - 1) / allineamento * allineamento;
        img.raw = vec![0; riga * h];
        for y in 0..h {
            for x in 0..w {
                let i = y * riga + x * 4;
                img.raw[i..i + 4].copy_from_slice(&[(x + y) as u8, y as u8, x as u8, 255]);
            }
        }
        (img.w, img.h) = (w, h);
        img
    }

    #[test]
    fn la_posta_degli_elementi() {
        let posta = Posta::default();
        assert!(!posta.dichiarato());
        posta.dichiara(true);
        assert!(posta.dichiarato());
        assert_eq!(posta.prendi(Duration::from_millis(5)), None);
        for k in 0..RISPOSTE_IN_CODA as u8 + 2 {
            posta.arrivata(vec![k]);
        }
        // Le due piu' vecchie buttate.
        assert_eq!(posta.prendi(Duration::ZERO), Some(vec![2]));
        posta.svuota();
        assert_eq!(posta.prendi(Duration::ZERO), None);
        // Una risposta che arriva mentre si aspetta.
        let posta = Arc::new(posta);
        let p2 = posta.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            p2.arrivata(b"ok".to_vec());
        });
        assert_eq!(posta.prendi(Duration::from_secs(5)), Some(b"ok".to_vec()));
        t.join().unwrap();
    }

    #[test]
    fn la_durata_e_la_fase() {
        use hbb_common::base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
        let l = |payload: &str| format!("{}.firma", URL_SAFE_NO_PAD.encode(payload));
        assert_eq!(
            durata_del_lasciapassare(&l(
                r#"{"v":2,"capacita":"schermo","porte":[],"durata":600}"#
            )),
            Some(600)
        );
        for altro in [
            r#"{"v":2,"capacita":"tunnel","porte":[22],"durata":600}"#,
            r#"{"v":1,"capacita":"schermo","durata":600}"#,
            r#"{"v":2,"capacita":"schermo","porte":[]}"#,
            r#"{"v":2,"capacita":"schermo","durata":-1}"#,
        ] {
            assert_eq!(durata_del_lasciapassare(&l(altro)), None, "{altro}");
        }
        assert_eq!(durata_del_lasciapassare("non un lasciapassare"), None);
        // Fase B: la scadenza dal collegamento; fase A: niente secondi.
        let ora = Instant::now();
        let mut v = Vista::default();
        assert_eq!((v.fase(), v.secondi_rimasti(ora)), (None, None));
        v.durata = Some(Duration::from_secs(600));
        v.collegata(true, ora);
        assert!(v.collegato);
        assert_eq!(v.fase(), Some("B"));
        assert_eq!(v.secondi_rimasti(ora + Duration::from_secs(100)), Some(500));
        assert_eq!(v.secondi_rimasti(ora + Duration::from_secs(700)), Some(0));
        let mut v = Vista {
            durata: Some(Duration::from_secs(600)),
            ..Default::default()
        };
        v.collegata(false, ora);
        assert_eq!((v.fase(), v.secondi_rimasti(ora)), (Some("A"), None));
    }

    #[test]
    fn i_pixel_secondo_formato_e_allineamento() {
        let img = immagine(5, 3, 64);
        let f = Fotogramma::da_immagine(1, 0, &img).unwrap();
        assert_eq!(f.pixel(4, 2), [4, 2, 6]);
        let mut rgba = img.clone();
        rgba.fmt = scrap::ImageFormat::ABGR;
        let f = Fotogramma::da_immagine(1, 0, &rgba).unwrap();
        assert_eq!(f.pixel(4, 2), [6, 2, 4]);
        // Il buffer piu' corto delle righe dichiarate si scarta.
        let mut corto = img;
        corto.raw.truncate(100);
        assert!(Fotogramma::da_immagine(1, 0, &corto).is_none());
    }

    #[test]
    fn riduzione_e_scala() {
        assert_eq!(misure_ridotte(1920, 1080), (1280, 720));
        assert_eq!(misure_ridotte(1080, 1920), (720, 1280));
        assert_eq!(misure_ridotte(1024, 768), (1024, 768));
        assert_eq!(misure_ridotte(3840, 1), (1280, 1));
        assert_eq!(scala(1024, 768), 1.0);
        assert!((scala(1920, 1080) - 2.0 / 3.0).abs() < 1e-9);
        let f = Fotogramma::da_immagine(1, 0, &immagine(1500, 10, 1)).unwrap();
        assert_eq!(f.ridotto().dimensions(), (1280, 9));
    }

    #[test]
    fn coordinate_riportate_al_vero() {
        // 1920 -> 1280: il pixel ridotto 0 e' il vero 0 o 1, l'ultimo resta dentro.
        assert_eq!(al_vero(0.0, 1280, 1920), Some(0));
        assert_eq!(al_vero(640.0, 1280, 1920), Some(960));
        assert_eq!(al_vero(1279.0, 1280, 1920), Some(1919));
        assert_eq!(al_vero(1279.99, 1280, 1920), Some(1919));
        assert_eq!(al_vero(1280.0, 1280, 1920), None);
        assert_eq!(al_vero(-0.5, 1280, 1920), None);
        assert_eq!(al_vero(f64::NAN, 1280, 1920), None);
        // Senza riduzione la coordinata e' quella vera.
        assert_eq!(al_vero(1023.0, 1024, 1024), Some(1023));
    }

    #[test]
    fn rettangolo_e_ritaglio() {
        let r = rettangolo_al_vero((10.0, 20.0, 100.0, 50.0), (1280, 720), (1920, 1080));
        assert_eq!(
            r,
            Some(Rettangolo {
                x: 15,
                y: 30,
                w: 150,
                h: 75
            })
        );
        // Fino al bordo, non oltre.
        let r = rettangolo_al_vero((1270.0, 710.0, 10.0, 10.0), (1280, 720), (1920, 1080));
        assert_eq!(
            r,
            Some(Rettangolo {
                x: 1905,
                y: 1065,
                w: 15,
                h: 15
            })
        );
        for sbagliato in [
            (1270.0, 0.0, 11.0, 10.0),
            (-1.0, 0.0, 10.0, 10.0),
            (0.0, 0.0, 0.0, 10.0),
            (0.0, 0.0, f64::NAN, 10.0),
        ] {
            assert_eq!(
                rettangolo_al_vero(sbagliato, (1280, 720), (1920, 1080)),
                None
            );
        }
        let f = Fotogramma::da_immagine(1, 0, &immagine(40, 30, 1)).unwrap();
        let ritaglio = f.ritaglio(Rettangolo {
            x: 30,
            y: 20,
            w: 10,
            h: 10,
        });
        assert_eq!(ritaglio.dimensions(), (10, 10));
        assert_eq!(ritaglio.get_pixel(9, 9).0, [39, 29, 68]);
    }

    #[test]
    fn numeri_e_fotogrammi_tenuti() {
        let occhi = Occhi::default();
        assert!(occhi.consegna().is_none());
        let img = immagine(8, 8, 1);
        occhi.arrivato(0, &img);
        let primo = occhi.consegna().unwrap();
        assert_eq!(primo.numero, 1);
        // Il fotogramma tenuto non si sovrascrive col successivo.
        occhi.arrivato(0, &immagine(8, 8, 1));
        assert_eq!(occhi.vista().numero, 2);
        assert_eq!(occhi.tenuto(1).unwrap().numero, 1);
        for _ in 0..TENUTI {
            occhi.arrivato(0, &img);
            occhi.consegna().unwrap();
        }
        assert!(occhi.tenuto(1).is_none());
        assert_eq!(occhi.vista().tenuti.len(), TENUTI);
        assert_eq!(occhi.vista().numero, 2 + TENUTI as u64);
    }

    /// Un rettangolo bianco nell'immagine BGRA di `immagine`.
    pub(in crate::remotek::cli) fn bianco(
        img: &mut scrap::ImageRgb,
        x0: usize,
        y0: usize,
        lato: usize,
    ) {
        let riga = img.raw.len() / img.h;
        for y in y0..y0 + lato {
            for x in x0..x0 + lato {
                img.raw[y * riga + x * 4..y * riga + x * 4 + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
    }

    #[test]
    fn miniature_e_soglie() {
        let img = immagine(1920, 1080, 64);
        let a = Fotogramma::da_immagine(1, 0, &img).unwrap().miniatura();
        assert_eq!((a.w, a.h), (160, 90));
        // Un cursore di testo (2x16 px) non basta; una finestra si'.
        let mut cursore = img.clone();
        bianco(&mut cursore, 500, 500, 2);
        let b = Fotogramma::da_immagine(2, 0, &cursore).unwrap().miniatura();
        assert!(!b.differisce(&a));
        let mut finestra = img.clone();
        bianco(&mut finestra, 500, 500, 100);
        let c = Fotogramma::da_immagine(3, 0, &finestra)
            .unwrap()
            .miniatura();
        assert!(c.differisce(&a));
        // Piu' piccolo della miniatura: mai ingrandito.
        let piccolo = Fotogramma::da_immagine(1, 0, &immagine(40, 10, 1))
            .unwrap()
            .miniatura();
        assert_eq!((piccolo.w, piccolo.h), (40, 10));
    }

    #[test]
    fn la_zona_attorno_al_punto() {
        let img = immagine(1920, 1080, 1);
        let prima = Fotogramma::da_immagine(1, 0, &img).unwrap();
        let mut lontano = img.clone();
        bianco(&mut lontano, 1000, 100, 50);
        let lontano = Fotogramma::da_immagine(2, 0, &lontano).unwrap();
        assert!(!zona_cambiata(&prima, &lontano, 100, 100));
        assert!(zona_cambiata(&prima, &lontano, 1020, 120));
        // Al bordo la zona resta dentro l'immagine.
        let mut angolo = img.clone();
        bianco(&mut angolo, 1900, 1060, 20);
        let angolo = Fotogramma::da_immagine(3, 0, &angolo).unwrap();
        assert!(zona_cambiata(&prima, &angolo, 1919, 1079));
        let altro = Fotogramma::da_immagine(4, 0, &immagine(1280, 1024, 1)).unwrap();
        assert!(zona_cambiata(&prima, &altro, 10, 10));
    }

    fn mini(numero: u64, chiare: usize) -> Arc<Miniatura> {
        let mut grigi = vec![0; 10];
        grigi[..chiare].fill(255);
        Arc::new(Miniatura {
            numero,
            w: 10,
            h: 1,
            grigi,
        })
    }

    /// L'attesa su un orologio finto, a passi di `OGNI_MINIATURA`: `arrivi`
    /// da' la miniatura che c'e' a quel momento (ms dall'azione).
    fn attendi(arrivi: impl Fn(u64) -> Arc<Miniatura>) -> (Esito, Option<Duration>, Duration) {
        let mut a = Attesa::nuova(Duration::from_secs(10), Some(mini(1, 0)));
        let mut ora = Duration::from_secs(10);
        loop {
            ora += OGNI_MINIATURA;
            let ms = (ora - Duration::from_secs(10)).as_millis() as u64;
            if let Some(e) = a.passo(ora, Some(arrivi(ms))) {
                return (e, a.cambiato_dopo(), ora - Duration::from_secs(10));
            }
        }
    }

    #[test]
    fn esiti_dopo_un_azione() {
        let ms = Duration::from_millis;
        // Niente di nuovo: nessun_cambiamento a 1 s.
        assert_eq!(
            attendi(|_| mini(1, 0)),
            (Esito::NessunCambiamento, None, ms(1000))
        );
        // Fotogrammi nuovi ma uguali (cursore): nessun_cambiamento.
        assert_eq!(attendi(|t| mini(t, 1)).0, Esito::NessunCambiamento);
        // Cambia a 120 ms e si ferma: quiete 300 ms dopo l'ultimo movimento.
        assert_eq!(
            attendi(|t| if t < 120 { mini(1, 0) } else { mini(2, 5) }),
            (Esito::Quiete, Some(ms(120)), ms(440))
        );
        // Un'animazione di 600 ms: quiete dopo l'ultimo fotogramma diverso.
        let animazione = |t: u64| {
            if t < 600 {
                mini(t / 40, (t / 40 % 2 * 5) as usize)
            } else {
                mini(100, 5)
            }
        };
        assert_eq!(attendi(animazione).0, Esito::Quiete);
        // Sempre in movimento: tetto a 3,5 s.
        assert_eq!(
            attendi(|t| mini(t, (t / 40 % 2 * 5) as usize)),
            (Esito::Tetto, Some(ms(40)), ms(3520))
        );
        // Il cambiamento dopo 1 s non conta.
        assert_eq!(
            attendi(|t| if t < 1200 { mini(1, 0) } else { mini(2, 5) }).0,
            Esito::NessunCambiamento
        );
        // Senza riferimento (nessun fotogramma prima) il primo che arriva e' un cambiamento.
        let mut a = Attesa::nuova(Duration::ZERO, None);
        assert_eq!(a.passo(ms(40), Some(mini(1, 0))), None);
        assert_eq!(a.passo(ms(400), None), Some(Esito::Quiete));
    }

    #[test]
    fn pausa_quando_una_persona_muove_il_mouse() {
        let occhi = Occhi::default();
        let t0 = Instant::now();
        // Lo snapshot iniziale non conta, anche senza input.
        occhi.cursore(t0);
        assert!(!occhi.vista().pausa);
        // Subito dopo il nostro input: e' il nostro movimento.
        occhi.input(t0);
        occhi.cursore(t0 + ESCLUSIONE_PC);
        assert!(!occhi.vista().pausa);
        occhi.cursore(t0 + ESCLUSIONE_PC + MARGINE_PAUSA + Duration::from_millis(1));
        assert!(occhi.vista().pausa);
        assert!(persona_al_mouse(None, t0));
    }

    #[test]
    fn il_cursore_remoto_resta_acceso() {
        let mut c = hbb_common::config::PeerConfig::default();
        c.disable_audio.v = false;
        opzioni_spente(&mut c);
        // Senza, i `CursorPosition` non arrivano e la pausa non scatta.
        assert!(c.show_remote_cursor.v);
        assert!(c.disable_audio.v && c.disable_clipboard.v && !c.privacy_mode.v);
        assert!(!c.follow_remote_cursor.v && !c.lock_after_session_end.v);
        assert!(CHAT_PAUSA.contains(&format!("{} s", CONTO_PAUSA.as_secs())));
    }

    #[test]
    fn i_messaggi_della_persona() {
        for t in [
            "continua",
            " Continua ",
            "▶",
            "▶\u{fe0f}",
            "PLAY",
            "\tplay\n",
        ] {
            assert_eq!(dalla_chat(t), "riparti", "{t:?}");
        }
        for t in ["stop", "  STOP", "Fermo ", "■"] {
            assert_eq!(dalla_chat(t), "fermo", "{t:?}");
        }
        for t in ["", "continua pure", "non ti fermare", "stop!", "⏸"] {
            assert_eq!(dalla_chat(t), "altro", "{t:?}");
        }
    }

    #[test]
    fn la_miniatura_anche_fra_due_campioni() {
        let occhi = Occhi::default();
        occhi.arrivato(0, &immagine(64, 64, 1));
        let mut img = immagine(64, 64, 1);
        bianco(&mut img, 0, 0, 64);
        // Il secondo arriva prima di `OGNI_MINIATURA`: il thread del video non la calcola.
        occhi.arrivato(0, &img);
        assert_eq!(occhi.vista().miniatura.as_ref().unwrap().numero, 1);
        assert_eq!(occhi.miniatura().unwrap().numero, 2);
    }
}
