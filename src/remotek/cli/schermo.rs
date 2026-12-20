//! `schermo <ID>` (ADR-0039, fase A): gli "occhi e mani" del pilota, l'agente
//! che lavora sullo schermo di un PC come una persona. Una sessione di
//! controllo normale (`DEFAULT_CONN`), accettata dal cliente come per un
//! tecnico; il pilota parla col CLI da un socket Unix (`pilota`).
//!
//! Qui la parte che non dipende dal sistema: i fotogrammi che arrivano dal
//! thread del video, la riduzione per il pilota e il ritaglio.

#[cfg(unix)]
pub(super) mod pilota;

use hbb_common::chrono::{DateTime, SecondsFormat, Utc};
use hbb_common::message_proto::DisplayInfo;
use image::{imageops::FilterType, Rgb, RgbImage};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Il lato lungo dell'immagine che il pilota guarda (mai ingrandita).
pub(super) const LATO_OSSERVA: u32 = 1280;
/// I fotogrammi consegnati con osserva che restano in memoria per zoom (e
/// agisci): pochi, perche' un 1920x1080 sono 8 MB.
pub(super) const TENUTI: usize = 4;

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

    pub(super) fn ora_di_arrivo(&self) -> String {
        self.arrivo.to_rfc3339_opts(SecondsFormat::Millis, true)
    }
}

/// Le opzioni della sessione che accenderebbero audio, appunti, file e
/// privacy (src/client.rs, `get_option_message`): spente. Quello che arriva
/// lo stesso si scarta (`io_loop` guarda `disable_*`, i metodi dei file del
/// `Gestore` sono vuoti).
pub(super) fn spegni_opzioni(lc: &mut crate::client::LoginConfigHandler) {
    let mut c = lc.load_config();
    c.disable_audio.v = true;
    c.disable_clipboard.v = true;
    c.sync_init_clipboard.v = false;
    c.enable_file_copy_paste.v = false;
    c.privacy_mode.v = false;
    c.view_only.v = false;
    c.show_remote_cursor.v = false;
    c.follow_remote_cursor.v = false;
    c.follow_remote_window.v = false;
    c.lock_after_session_end.v = false;
    lc.save_config(c);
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
}

/// Lo stato condiviso fra il `Gestore` della sessione e il pilota.
#[derive(Default)]
pub(super) struct Occhi {
    vista: Mutex<Vista>,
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
        }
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
}
