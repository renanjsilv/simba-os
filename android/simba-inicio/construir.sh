#!/bin/bash
# Constrói simba-inicio.apk (tela inicial preta do Simba para o Waydroid) de forma reprodutível.
#   ANDROID_SDK (padrão ~/sdk/android, build-tools 36.0.0, platforms/android-35) e um JDK 17+.
#   Chave de assinatura: $CHAVE (padrão ~/.local/share/simba-inicio/chave.jks; criada se faltar).
#   Atualizar o app instalado exige a MESMA chave (senão: pm uninstall com.simba.inicio antes).
# Saída: ../../pacotes/simba-apps/raiz/usr/share/simba-apps/apk/simba-inicio.apk
set -euo pipefail
cd "$(dirname "$0")"
SDK=${ANDROID_SDK:-$HOME/sdk/android}
BT=$SDK/build-tools/36.0.0
JAR=$SDK/platforms/android-35/android.jar
[ -d "$HOME/sdk/jdk21/bin" ] && export PATH="$HOME/sdk/jdk21/bin:$PATH"
CHAVE=${CHAVE:-$HOME/.local/share/simba-inicio/chave.jks}
SAIDA=../../pacotes/simba-apps/raiz/usr/share/simba-apps/apk/simba-inicio.apk
# versionCode = INICIO_VERSAO do janelas.py (ele reinstala quando o número sobe)
VERSAO=$(sed -n 's/^INICIO_VERSAO = \([0-9]*\).*/\1/p' "$(dirname "$SAIDA")/janelas.py")
[ -n "$VERSAO" ] || { echo "INICIO_VERSAO não encontrado no janelas.py" >&2; exit 1; }
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
"$BT/aapt2" link --manifest AndroidManifest.xml -I "$JAR" --min-sdk-version 30 --target-sdk-version 33 \
  --version-code "$VERSAO" --version-name "1.$VERSAO" -o "$T/base.apk"
mkdir "$T/cls" "$T/dex"
javac --release 17 -nowarn -Xlint:-deprecation -cp "$JAR" -d "$T/cls" $(find src -name '*.java')
"$BT/d8" --release --min-api 30 --lib "$JAR" --output "$T/dex" $(find "$T/cls" -name '*.class')
(cd "$T/dex" && zip -q -X "$T/base.apk" classes.dex)
"$BT/zipalign" -p -f 4 "$T/base.apk" "$T/alinhado.apk"
if [ ! -f "$CHAVE" ]; then
  mkdir -p "$(dirname "$CHAVE")"
  keytool -genkeypair -keystore "$CHAVE" -storepass simba-inicio -keypass simba-inicio -alias simba \
    -keyalg RSA -keysize 2048 -validity 36500 -dname "CN=Simba OS" >/dev/null
fi
"$BT/apksigner" sign --ks "$CHAVE" --ks-pass pass:simba-inicio --key-pass pass:simba-inicio \
  --out "$SAIDA" "$T/alinhado.apk"
"$BT/apksigner" verify "$SAIDA"
echo "ok: $SAIDA"
