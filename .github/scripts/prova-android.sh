#!/usr/bin/env bash
# Prova di avvio dell'APK sull'emulatore: senza blocco schermo l'app si chiude;
# col PIN chiede lo sblocco, si apre col PIN giusto e si chiude se si rinuncia.
# Poi accende la condivisione dello schermo e il servizio di accessibilita'.
# Uso: prova-android.sh <file.apk>   Risultati in prova/
set -euo pipefail
APP=it.infinitek.remotek
ATT="$APP/com.carriez.flutter_hbb.MainActivity"
mkdir -p prova
trap 'adb logcat -d > prova/logcat.txt; adb exec-out screencap -p > prova/ultima.png || true' EXIT
davanti() { grep -m1 -E 'topResumedActivity|mResumedActivity' <<<"$(adb shell dumpsys activity activities)" || true; }
e_davanti() { grep -qE "$1" <<<"$(davanti)"; }
aspetta() { # aspetta <regex> <cosa>
  for _ in $(seq 1 30); do
    if e_davanti "$1"; then echo "ok      $2"; return 0; fi
    sleep 1
  done
  echo "ERRORE  $2: davanti c'e' $(davanti)"; return 1
}

tocca() { # tocca <testo>: preme l'elemento con quel testo
  local xy
  for _ in $(seq 1 25); do
    adb shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1 || true
    adb exec-out cat /sdcard/ui.xml > prova/ui.xml || true
    xy=$(python3 -I - "$1" prova/ui.xml <<'PY' || true
import re, sys
import xml.etree.ElementTree as ET
for n in ET.parse(sys.argv[2]).iter("node"):
    righe = (n.get("text", "") + "\n" + n.get("content-desc", "")).split("\n")
    if sys.argv[1] in righe and n.get("enabled") == "true":
        a, b, c, d = map(int, re.findall(r"\d+", n.get("bounds")))
        print((a + c) // 2, (b + d) // 2)
        break
PY
)
    # shellcheck disable=SC2086 # due numeri, due argomenti
    if [ -n "$xy" ]; then adb shell input tap $xy; echo "ok      tocca $1"; sleep 2; return 0; fi
    sleep 1
  done
  adb exec-out screencap -p > "prova/manca.png"
  echo "ERRORE  non trovo '$1'"; return 1
}

adb shell cmd connectivity airplane-mode enable
adb install "$1"
adb logcat -c

adb shell am start -n "$ATT"
sleep 10
if e_davanti "$APP"; then echo "ERRORE  aperta senza blocco schermo"; exit 1; fi
echo "ok      senza blocco schermo si chiude"

adb shell locksettings set-pin 1234
adb shell am start -n "$ATT"
aspetta 'ConfirmLock|ConfirmDeviceCredential' "chiede lo sblocco"
sleep 3 # il campo del PIN compare dopo la finestra
adb shell input text 1234
adb shell input keyevent 66
aspetta "$APP" "si apre col PIN"
sleep 15
e_davanti "$APP"
adb exec-out screencap -p > prova/avvio.png
adb shell pidof "$APP"

# Il telefono si fa comandare. I due consensi di sistema si danno da adb.
adb shell pm grant "$APP" android.permission.POST_NOTIFICATIONS
adb shell appops set "$APP" PROJECT_MEDIA allow
tocca "Condividi schermo"
adb exec-out screencap -p > prova/condividi.png
tocca "Avvia servizio"
adb shell input swipe 160 500 160 150 # il pulsante sta sotto il bordo
sleep 2
tocca "Accetto"
tocca "OK"
sleep 5
adb exec-out screencap -p > prova/servizio.png
adb shell dumpsys activity services "$APP" > prova/servizi.txt
grep -qE 'isForeground=true.*types=(0x)?0*20 ' prova/servizi.txt
echo "ok      condivisione accesa, servizio in primo piano"
adb shell settings put secure enabled_accessibility_services "$APP/com.carriez.flutter_hbb.InputService"
adb shell settings put secure accessibility_enabled 1
sleep 5
adb shell dumpsys accessibility > prova/accessibilita.txt
grep -q 'Remotek' <<<"$(grep -A3 'Bound services' prova/accessibilita.txt)"
echo "ok      servizio di accessibilita' attivo"

adb shell am force-stop "$APP"
adb shell am start -n "$ATT"
aspetta 'ConfirmLock|ConfirmDeviceCredential' "richiede lo sblocco al riavvio"
adb shell input keyevent 4
sleep 3
if e_davanti "$APP"; then adb shell input keyevent 4; sleep 3; fi
if e_davanti "$APP"; then echo "ERRORE  aperta senza PIN"; exit 1; fi
echo "ok      se si rinuncia si chiude"

if adb logcat -d | grep -E "FATAL EXCEPTION|Fatal signal"; then echo "ERRORE  arresto anomalo"; exit 1; fi
echo "prova riuscita"
