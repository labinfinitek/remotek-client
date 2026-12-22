//! La lettura vera dell'elenco con UI Automation (solo Windows), nel thread
//! del `Lettore`: COM inizializzato una volta (MTA), `IUIAutomation2` con i
//! limiti di tempo per chiamata, una `IUIAutomationCacheRequest` per le
//! proprieta' di un livello alla volta (vista "control view"). Il valore
//! (`ValuePattern`) non sta nella cache: si chiede elemento per elemento,
//! e mai a un campo password o con `IsPassword` illeggibile.

use super::{raccogli, Finestra, Lettore, Lettura, Nodo, Proprieta, Risposta, Tipo};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use windows::core::{Interface, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, DESKTOP_CONTROL_FLAGS,
    DESKTOP_READOBJECTS, UOI_NAME,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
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
/// Il desktop di input quando l'utente lavora; ogni altro (Winlogon, lo
/// screen saver) e' bloccato.
const DESKTOP_UTENTE: &str = "Default";
/// I processi della schermata di blocco e dell'accesso.
const PROCESSI_DI_BLOCCO: [&str; 2] = ["logonui.exe", "lockapp.exe"];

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

/// Il `Lettore` con UI Automation.
pub fn lettore() -> Lettore {
    Lettore::nuovo(Arc::new(|| {
        Box::new(LetturaUia::nuova()) as Box<dyn Lettura>
    }))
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
    uia: Option<Uia>,
    eseguibile: Option<PathBuf>,
}

impl LetturaUia {
    fn nuova() -> Self {
        let uia = Uia::nuova()
            .map_err(|e| hbb_common::log::warn!("elementi: UI Automation non disponibile: {e}"))
            .ok();
        let eseguibile = std::env::current_exe()
            .map_err(|e| hbb_common::log::warn!("elementi: eseguibile di Remotek: {e}"))
            .ok();
        Self { uia, eseguibile }
    }
}

impl Lettura for LetturaUia {
    fn leggi(&mut self, n: u64, scadenza: Instant) -> Risposta {
        let Some(uia) = &self.uia else {
            return Risposta::errore(n, "non_disponibile");
        };
        // Prima di tutto, e nel dubbio bloccato: niente si legge.
        if desktop_bloccato() {
            return Risposta::errore(n, "schermo_bloccato");
        }
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_invalid() {
            return Risposta::errore(n, "nessuna_finestra");
        }
        let (processo, file) = processo(hwnd, self.eseguibile.as_deref());
        if PROCESSI_DI_BLOCCO.contains(&file.to_lowercase().as_str()) {
            return Risposta::errore(n, "schermo_bloccato");
        }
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

/// Il desktop di input non e' quello dell'utente (blocco, accesso, UAC), o
/// non si riesce a saperlo.
fn desktop_bloccato() -> bool {
    unsafe {
        let desktop = match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) {
            Ok(d) => d,
            Err(e) => {
                hbb_common::log::debug!("elementi: desktop di input: {e}");
                return true;
            }
        };
        let mut nome = [0u16; 64];
        let letto = GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(nome.as_mut_ptr().cast()),
            (nome.len() * 2) as u32,
            None,
        );
        if let Err(e) = CloseDesktop(desktop) {
            hbb_common::log::debug!("elementi: CloseDesktop: {e}");
        }
        match letto {
            Ok(()) => {
                let fine = nome.iter().position(|c| *c == 0).unwrap_or(nome.len());
                !String::from_utf16_lossy(&nome[..fine]).eq_ignore_ascii_case(DESKTOP_UTENTE)
            }
            Err(e) => {
                hbb_common::log::debug!("elementi: nome del desktop di input: {e}");
                true
            }
        }
    }
}

/// Il processo della finestra: il nome da mostrare (con "(Remotek)" se e'
/// lo stesso eseguibile di questo processo) e il nome del file.
fn processo(hwnd: HWND, nostro: Option<&Path>) -> (String, String) {
    let percorso = match percorso_del_processo(hwnd) {
        Ok(p) => p,
        Err(e) => {
            hbb_common::log::debug!("elementi: processo della finestra: {e}");
            return ("sconosciuto".to_owned(), String::new());
        }
    };
    let file = percorso
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stesso = nostro.is_some_and(|n| {
        n.to_string_lossy()
            .eq_ignore_ascii_case(&percorso.to_string_lossy())
    });
    let mostrato = if stesso {
        format!("{file} (Remotek)")
    } else {
        file.clone()
    };
    (mostrato, file)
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
