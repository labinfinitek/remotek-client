//! La lettura vera dell'elenco con UI Automation (solo Windows), nel thread
//! del `Lettore`: COM inizializzato una volta (MTA), `IUIAutomation2` con i
//! limiti di tempo per chiamata, una `IUIAutomationCacheRequest` per le
//! proprieta' di un livello alla volta (vista "control view"). Il valore
//! (`ValuePattern`) non sta nella cache: si chiede elemento per elemento,
//! e mai a un campo password o con `IsPassword` illeggibile. Prima di
//! leggere: desktop di input, sessione e processo della finestra
//! (`bloccato`), e il thread agganciato al desktop di input.

use super::{
    bloccato, desktop_bloccato, raccogli, Finestra, Lettore, Lettura, Nodo, Proprieta, Risposta,
    Tipo,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Instant;
use windows::core::{Interface, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, GetThreadDesktop, GetUserObjectInformationW, OpenInputDesktop, SetThreadDesktop,
    DESKTOP_ACCESS_FLAGS, DESKTOP_CONTROL_FLAGS, DESKTOP_CREATEMENU, DESKTOP_CREATEWINDOW,
    DESKTOP_ENUMERATE, DESKTOP_HOOKCONTROL, DESKTOP_READOBJECTS, DESKTOP_WRITEOBJECTS, HDESK,
    UOI_NAME,
};
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::Variant::{
    VariantClear, VariantToBoolean, VariantToInt32, VARIANT, VT_BSTR, VT_EMPTY,
};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

/// Il limite di UI Automation per una chiamata fra processi (connessione e
/// transazione), in millisecondi: un programma appeso non tiene il thread
/// oltre la richiesta.
const TEMPO_CHIAMATA_MS: u32 = 1000;
/// I diritti sul desktop di input: leggerne il nome e agganciarci il thread.
const DIRITTI_DESKTOP: DESKTOP_ACCESS_FLAGS = DESKTOP_ACCESS_FLAGS(
    DESKTOP_READOBJECTS.0
        | DESKTOP_ENUMERATE.0
        | DESKTOP_WRITEOBJECTS.0
        | DESKTOP_CREATEWINDOW.0
        | DESKTOP_CREATEMENU.0
        | DESKTOP_HOOKCONTROL.0,
);

/// Le proprieta' nella cache, per ogni elemento.
const IN_CACHE: [UIA_PROPERTY_ID; 14] = [
    UIA_ControlTypePropertyId,
    UIA_NamePropertyId,
    UIA_AutomationIdPropertyId,
    UIA_BoundingRectanglePropertyId,
    UIA_IsOffscreenPropertyId,
    UIA_IsEnabledPropertyId,
    UIA_HasKeyboardFocusPropertyId,
    UIA_IsPasswordPropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_IsGridItemPatternAvailablePropertyId,
];

/// Il `Lettore` con UI Automation, uno per il processo: un solo thread
/// delle letture per tutte le connessioni.
pub fn lettore() -> &'static Lettore {
    static LETTORE: OnceLock<Lettore> = OnceLock::new();
    LETTORE.get_or_init(|| {
        Lettore::nuovo(Arc::new(|| {
            Box::new(LetturaUia::nuova()) as Box<dyn Lettura>
        }))
    })
}

/// L'elenco `n` fuori dal ciclo della connessione: chi aspetta (al massimo
/// `TEMPO_RICHIESTA`) e' un thread del pool bloccante di Tokio, la lettura
/// resta nel thread delle letture; `invia` riceve la risposta.
pub fn rispondi(n: u64, invia: impl FnOnce(Risposta) + Send + 'static) {
    hbb_common::tokio::task::spawn_blocking(move || invia(lettore().chiedi(n)));
}

struct Uia {
    uia: IUIAutomation,
    cache: IUIAutomationCacheRequest,
}

impl Uia {
    /// Nel thread delle letture: COM, l'oggetto e la richiesta con cache.
    fn nuova() -> windows::core::Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let uia2: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            uia2.SetConnectionTimeout(TEMPO_CHIAMATA_MS)?;
            uia2.SetTransactionTimeout(TEMPO_CHIAMATA_MS)?;
            let uia: IUIAutomation = uia2.cast()?;
            let cache = uia.CreateCacheRequest()?;
            for p in IN_CACHE {
                cache.AddProperty(p)?;
            }
            cache.SetTreeScope(TreeScope(TreeScope_Element.0 | TreeScope_Children.0))?;
            cache.SetTreeFilter(&uia.ControlViewCondition()?)?;
            Ok(Self { uia, cache })
        }
    }
}

struct LetturaUia {
    /// COM e UI Automation, preparati alla prima lettura (dopo l'aggancio al
    /// desktop di input): `None` prima o se non si preparano.
    uia: Option<Uia>,
    provato: bool,
    eseguibile: Option<PathBuf>,
    /// Il desktop di input agganciato al thread da noi: in uso, non si
    /// chiude finche' non lo sostituisce un altro.
    agganciato: Option<HDESK>,
}

impl LetturaUia {
    fn nuova() -> Self {
        let eseguibile = std::env::current_exe()
            .map_err(|e| hbb_common::log::warn!("elementi: eseguibile di Remotek: {e}"))
            .ok();
        Self {
            uia: None,
            provato: false,
            eseguibile,
            agganciato: None,
        }
    }

    /// Il thread sul desktop di input `input` (gia' controllato: e' quello
    /// dell'utente). `GetForegroundWindow` guarda il desktop del thread, e
    /// `--server` parte senza `lpDesktop`; chi manda mouse e tastiera lo
    /// segue con `try_change_desktop`, questo thread qui. Se non riesce, una
    /// riga di warn e la lettura prosegue.
    fn aggancia(&mut self, input: HDESK, nome: &str) {
        let attuale = unsafe { GetThreadDesktop(GetCurrentThreadId()) }
            .ok()
            .and_then(nome_desktop);
        if attuale.is_some_and(|a| a.eq_ignore_ascii_case(nome)) {
            chiudi(input);
            return;
        }
        match unsafe { SetThreadDesktop(input) } {
            Ok(()) => {
                if let Some(vecchio) = self.agganciato.replace(input) {
                    chiudi(vecchio);
                }
            }
            Err(e) => {
                hbb_common::log::warn!("elementi: thread non agganciato al desktop {nome}: {e}");
                chiudi(input);
            }
        }
    }

    /// COM e UI Automation alla prima lettura; `false` se non ci sono.
    fn prepara(&mut self) -> bool {
        if !self.provato {
            self.provato = true;
            self.uia = Uia::nuova()
                .map_err(|e| hbb_common::log::warn!("elementi: UI Automation non disponibile: {e}"))
                .ok();
        }
        self.uia.is_some()
    }
}

impl Lettura for LetturaUia {
    fn leggi(&mut self, n: u64, scadenza: Instant) -> Risposta {
        // Prima di tutto, e nel dubbio bloccato: niente si legge.
        let input =
            match unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DIRITTI_DESKTOP) } {
                Ok(d) => Some(d),
                Err(e) => {
                    hbb_common::log::debug!("elementi: desktop di input: {e}");
                    None
                }
            };
        let desktop = input.and_then(nome_desktop);
        // La lettura di src/remotek/blocco.rs (sessione, utente, blocco WTS,
        // desktop, LogonUI): ogni cosa illeggibile vale bloccato, mentre
        // `crate::platform::is_locked` con la lettura fallita dice "sbloccato".
        let pc_bloccato = super::super::blocco::bloccato(&super::super::blocco::leggi());
        let (Some(input), Some(nome)) = (input, desktop.as_deref()) else {
            if let Some(d) = input {
                chiudi(d);
            }
            return Risposta::errore(n, "schermo_bloccato");
        };
        if desktop_bloccato(Some(nome), pc_bloccato) {
            chiudi(input);
            return Risposta::errore(n, "schermo_bloccato");
        }
        self.aggancia(input, nome);
        if !self.prepara() {
            return Risposta::errore(n, "non_disponibile");
        }
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_invalid() {
            return Risposta::errore(n, "nessuna_finestra");
        }
        let (processo, file) = processo(hwnd, self.eseguibile.as_deref());
        if bloccato(Some(nome), pc_bloccato, file.as_deref()) {
            return Risposta::errore(n, "schermo_bloccato");
        }
        let Some(uia) = &self.uia else {
            return Risposta::errore(n, "non_disponibile");
        };
        let radice = match unsafe { uia.uia.ElementFromHandleBuildCache(hwnd, &uia.cache) } {
            Ok(e) => NodoUia {
                e,
                cache: &uia.cache,
                figli_in_cache: true,
            },
            Err(e) => {
                hbb_common::log::debug!("elementi: finestra in primo piano: {e}");
                return Risposta::errore(n, "finestra_illeggibile");
            }
        };
        let finestra = Finestra {
            titolo: radice.proprieta().nome,
            processo,
        };
        raccogli(
            n,
            &radice,
            finestra,
            schermo_virtuale(),
            scadenza,
            &Instant::now,
        )
    }
}

fn chiudi(d: HDESK) {
    if let Err(e) = unsafe { CloseDesktop(d) } {
        hbb_common::log::debug!("elementi: CloseDesktop: {e}");
    }
}

/// Il nome di un desktop (`Default`, `Winlogon`...); `None` se non si legge.
fn nome_desktop(d: HDESK) -> Option<String> {
    let mut nome = [0u16; 64];
    let letto = unsafe {
        GetUserObjectInformationW(
            HANDLE(d.0),
            UOI_NAME,
            Some(nome.as_mut_ptr().cast()),
            (nome.len() * 2) as u32,
            None,
        )
    };
    match letto {
        Ok(()) => {
            let fine = nome.iter().position(|c| *c == 0).unwrap_or(nome.len());
            Some(String::from_utf16_lossy(&nome[..fine]))
        }
        Err(e) => {
            hbb_common::log::debug!("elementi: nome del desktop: {e}");
            None
        }
    }
}

/// Il processo della finestra: il nome da mostrare (con "(Remotek)" se e'
/// lo stesso eseguibile di questo processo) e il nome del file, `None` se
/// non si legge.
fn processo(hwnd: HWND, nostro: Option<&Path>) -> (String, Option<String>) {
    let percorso = match percorso_del_processo(hwnd) {
        Ok(p) => p,
        Err(e) => {
            hbb_common::log::debug!("elementi: processo della finestra: {e}");
            return ("sconosciuto".to_owned(), None);
        }
    };
    let Some(file) = percorso
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .filter(|f| !f.is_empty())
    else {
        return ("sconosciuto".to_owned(), None);
    };
    let stesso = nostro.is_some_and(|n| {
        n.to_string_lossy()
            .eq_ignore_ascii_case(&percorso.to_string_lossy())
    });
    let mostrato = if stesso {
        format!("{file} (Remotek)")
    } else {
        file.clone()
    };
    (mostrato, Some(file))
}

fn percorso_del_processo(hwnd: HWND) -> windows::core::Result<PathBuf> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
        let mut buf = [0u16; 1024];
        let mut lungo = buf.len() as u32;
        let letto =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut lungo);
        if let Err(e) = CloseHandle(h) {
            hbb_common::log::debug!("elementi: CloseHandle: {e}");
        }
        letto?;
        let lungo = (lungo as usize).min(buf.len());
        Ok(PathBuf::from(String::from_utf16_lossy(&buf[..lungo])))
    }
}

/// Lo schermo virtuale `[x, y, w, h]` in pixel fisici (il processo e'
/// consapevole dei DPI per monitor).
fn schermo_virtuale() -> [i32; 4] {
    unsafe {
        [
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        ]
    }
}

/// Un `VARIANT` che si libera da solo.
struct Variante(VARIANT);

impl Variante {
    fn vuota(&self) -> bool {
        unsafe { self.0.Anonymous.Anonymous.vt == VT_EMPTY }
    }

    fn vero(&self) -> Option<bool> {
        if self.vuota() {
            return None;
        }
        unsafe { VariantToBoolean(&self.0) }
            .ok()
            .map(|b| b.as_bool())
    }

    fn intero(&self) -> Option<i32> {
        if self.vuota() {
            return None;
        }
        unsafe { VariantToInt32(&self.0) }.ok()
    }

    fn testo(&self) -> Option<String> {
        unsafe {
            let v = &self.0.Anonymous.Anonymous;
            (v.vt == VT_BSTR).then(|| v.Anonymous.bstrVal.to_string())
        }
    }
}

impl Drop for Variante {
    fn drop(&mut self) {
        if let Err(e) = unsafe { VariantClear(&mut self.0) } {
            hbb_common::log::debug!("elementi: VariantClear: {e}");
        }
    }
}

struct NodoUia<'a> {
    e: IUIAutomationElement,
    cache: &'a IUIAutomationCacheRequest,
    /// Costruito con la cache dei figli (la finestra); gli altri la chiedono.
    figli_in_cache: bool,
}

impl NodoUia<'_> {
    /// Una proprieta' dalla cache; `None` se non c'e' o non si legge.
    fn in_cache(&self, id: UIA_PROPERTY_ID) -> Option<Variante> {
        unsafe { self.e.GetCachedPropertyValue(id) }
            .ok()
            .map(Variante)
    }

    fn vero(&self, id: UIA_PROPERTY_ID) -> Option<bool> {
        self.in_cache(id)?.vero()
    }
}

/// Il tipo per il pilota dal tipo di controllo di UI Automation (i nomi
/// delle costanti sono quelli di Windows).
#[allow(non_upper_case_globals)]
fn tipo(id: UIA_CONTROLTYPE_ID, griglia: bool) -> Tipo {
    match id {
        UIA_ButtonControlTypeId | UIA_SplitButtonControlTypeId => Tipo::Pulsante,
        UIA_TextControlTypeId => Tipo::Testo,
        UIA_EditControlTypeId | UIA_DocumentControlTypeId => Tipo::Campo,
        UIA_MenuControlTypeId | UIA_MenuBarControlTypeId => Tipo::Menu,
        UIA_MenuItemControlTypeId | UIA_ListItemControlTypeId | UIA_TreeItemControlTypeId => {
            Tipo::Voce
        }
        UIA_CheckBoxControlTypeId => Tipo::Casella,
        UIA_RadioButtonControlTypeId => Tipo::Opzione,
        UIA_ComboBoxControlTypeId => Tipo::Combinata,
        UIA_TabItemControlTypeId => Tipo::Scheda,
        UIA_DataItemControlTypeId => Tipo::Riga,
        UIA_HeaderItemControlTypeId => Tipo::Cella,
        UIA_CustomControlTypeId if griglia => Tipo::Cella,
        UIA_TreeControlTypeId => Tipo::Albero,
        UIA_HyperlinkControlTypeId => Tipo::Link,
        UIA_WindowControlTypeId => Tipo::Finestra,
        _ => Tipo::Altro,
    }
}

impl Nodo for NodoUia<'_> {
    fn proprieta(&self) -> Proprieta {
        let e = &self.e;
        let testo = |b: windows::core::Result<windows::core::BSTR>| {
            b.map(|b| b.to_string()).unwrap_or_default()
        };
        let (controllo, nome, id, rettangolo) = unsafe {
            (
                e.CachedControlType(),
                testo(e.CachedName()),
                testo(e.CachedAutomationId()),
                e.CachedBoundingRectangle(),
            )
        };
        let griglia = self.vero(UIA_IsGridItemPatternAvailablePropertyId) == Some(true);
        let r = rettangolo.ok().and_then(|r| {
            let w = i32::try_from(i64::from(r.right) - i64::from(r.left)).ok()?;
            let h = i32::try_from(i64::from(r.bottom) - i64::from(r.top)).ok()?;
            Some([r.left, r.top, w, h])
        });
        let disponibile = |id| self.vero(id) == Some(true);
        let spuntato = if disponibile(UIA_IsTogglePatternAvailablePropertyId) {
            // ToggleState: 0 spento, 1 acceso, 2 indeterminato.
            match self
                .in_cache(UIA_ToggleToggleStatePropertyId)
                .and_then(|v| v.intero())
            {
                Some(0) => Some(false),
                Some(1) => Some(true),
                _ => None,
            }
        } else {
            None
        };
        let selezionato = if disponibile(UIA_IsSelectionItemPatternAvailablePropertyId) {
            self.vero(UIA_SelectionItemIsSelectedPropertyId)
        } else {
            None
        };
        Proprieta {
            tipo: controllo.map_or(Tipo::Altro, |c| tipo(c, griglia)),
            nome,
            id: Some(id),
            r,
            // Illeggibile: fuori, come senza rettangolo.
            fuori_schermo: self.vero(UIA_IsOffscreenPropertyId) != Some(false),
            abilitato: self.vero(UIA_IsEnabledPropertyId) == Some(true),
            focus: self.vero(UIA_HasKeyboardFocusPropertyId) == Some(true),
            // `None` se non si legge: vale come password.
            password: self.vero(UIA_IsPasswordPropertyId),
            ha_valore: disponibile(UIA_IsValuePatternAvailablePropertyId),
            selezionato,
            spuntato,
        }
    }

    fn valore(&self) -> Option<String> {
        // Una chiamata viva: il valore non e' mai nella cache (password).
        match unsafe { self.e.GetCurrentPropertyValue(UIA_ValueValuePropertyId) } {
            Ok(v) => Variante(v).testo(),
            Err(e) => {
                hbb_common::log::debug!("elementi: valore: {e}");
                None
            }
        }
    }

    fn figli(&self) -> Result<Vec<Self>, String> {
        let e = if self.figli_in_cache {
            self.e.clone()
        } else {
            unsafe { self.e.BuildUpdatedCache(self.cache) }.map_err(|e| e.to_string())?
        };
        let elenco = match unsafe { e.GetCachedChildren() } {
            Ok(a) => a,
            // Nessun figlio: UI Automation restituisce un puntatore nullo.
            Err(e) if e.code().is_ok() => return Ok(Vec::new()),
            Err(e) => return Err(e.to_string()),
        };
        let quanti = unsafe { elenco.Length() }.map_err(|e| e.to_string())?;
        let mut figli = Vec::with_capacity(quanti.max(0) as usize);
        for k in 0..quanti {
            let e = unsafe { elenco.GetElement(k) }.map_err(|e| e.to_string())?;
            figli.push(NodoUia {
                e,
                cache: self.cache,
                figli_in_cache: false,
            });
        }
        Ok(figli)
    }
}
