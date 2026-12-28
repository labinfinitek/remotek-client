#!/usr/bin/env bash
# Controlla un APK di Remotek: identificativo, nome, collegamento remotek://,
# solo i permessi e i servizi attesi. Uso: controllo-apk.sh <file.apk>  (serve ANDROID_HOME)
set -euo pipefail
apk=$1
aapt=$(find "$ANDROID_HOME/build-tools" -name aapt | sort -V | tail -n 1)
badging=$("$aapt" dump badging "$apk")
manifest=$("$aapt" dump xmltree "$apk" AndroidManifest.xml)
errori=0
no() { echo "ERRORE  $1"; errori=$((errori + 1)); }

grep -q "^package: name='it.infinitek.remotek'" <<<"$badging" || no "identificativo"
grep -q "^application-label:'Remotek'" <<<"$badging" || no "nome"
grep -q "^sdkVersion:'24'" <<<"$badging" || no "minSdkVersion 24, il minimo della protezione di Google Play"
grep -q "^targetSdkVersion:'36'" <<<"$badging" || no "targetSdkVersion 36, il minimo di Google Play"
grep -q 'android:scheme.*"remotek"' <<<"$manifest" || no "schema remotek://"
if grep -qE 'android:scheme.*"rustdesk"' <<<"$manifest"; then no "schema rustdesk://"; fi

ammessi='INTERNET|ACCESS_NETWORK_STATE|RECORD_AUDIO|WAKE_LOCK|POST_NOTIFICATIONS|FOREGROUND_SERVICE|FOREGROUND_SERVICE_MEDIA_PROJECTION'
permessi=$(sed -nE "s/^uses-permission: name='([^']+)'.*/\1/p" <<<"$badging")
echo "permessi:"; echo "$permessi"
# DYNAMIC_RECEIVER_NOT_EXPORTED lo aggiunge androidx.core, interno all'app.
altri=$(grep -vE "^android\.permission\.($ammessi)$|\.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION$" <<<"$permessi" || true)
[ -z "$altri" ] || no "permessi non attesi: $altri"
for servizio in MainService InputService; do
  grep -q "flutter_hbb\.$servizio" <<<"$manifest" || no "manca il servizio $servizio"
done
if grep -qE '\.BootReceiver|\.FloatingWindowService' <<<"$manifest"; then
  no "avvio al boot o finestra sopra le altre"
fi
[ "$errori" -eq 0 ] && echo "APK a posto"
