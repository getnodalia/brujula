# Vídeo y música con DRM (Netflix, Disney+, Prime Video, Spotify…)

> **Desde 0.13.0 el contenido protegido se ve dentro de la pestaña**, con el
> [Reproductor de Brújula](#reproductor-de-brújula), sin ventana aparte. El resto de esta página
> explica por qué el motor normal no puede y qué alternativas hay.

**Resumen:** el motor de Brújula, WebKitGTK, no puede reproducir contenido con DRM. Al abrir un
sitio así, Brújula muestra esa pestaña con un reproductor que sí puede, que se descarga la primera
vez, o te ofrece abrirla en un navegador de tu equipo (Chrome, Edge, Firefox, Vivaldi, Brave u
Opera).

## Por qué no lo reproduce el motor de Brújula

Estas plataformas cifran el vídeo y solo entregan la clave a un módulo de descifrado
(**Widevine**) que el navegador carga mediante las *Encrypted Media Extensions* (EME). Comprobado
con WebKitGTK 2.52 real, con `enable-encrypted-media` activado:

```
typeof navigator.requestMediaKeySystemAccess   →  "undefined"
typeof MediaKeys                               →  "undefined"
```

- Las compilaciones de WebKitGTK que empaquetan las distribuciones (Arch, Ubuntu, Fedora…)
  dejan EME fuera: `ENABLE_ENCRYPTED_MEDIA` solo está activo en las compilaciones
  experimentales (`OptionsGTK.cmake`).
- Aun con EME compilado, WebKitGTK no sabe cargar Widevine. La única vía es el puente
  Thunder/OpenCDM (`ENABLE_THUNDER`), que solo se activa en modo desarrollador y exige
  compilar WebKit a mano.
- Widevine es un binario cerrado de Google, con licencia. En Linux de escritorio solo está
  disponible con Chrome, Edge, Firefox y los navegadores que han firmado un acuerdo con Google.
  Redistribuirlo con Brújula necesita ese acuerdo. Además, en un navegador que no es Chrome,
  el módulo comprueba que quien lo carga está firmado por Google.
- En Linux de escritorio Widevine solo llega a **L3** (por software), sea cual sea el navegador;
  la calidad máxima la fija cada servicio (ver «Calidad máxima» más abajo).

Por eso el contenido protegido lo dibuja otro motor.

## Calidad máxima (investigado 2026-11-14)

- **L1 (hardware) no existe en Linux de escritorio**: ningún navegador de Linux lo consigue; exige
  un entorno de ejecución de confianza certificado por Google (Android certificado, Android TV,
  Chromebooks con DRM por hardware). Waydroid solo da L3 porque L1 se certifica por dispositivo
  ([issue de Waydroid](https://github.com/waydroid/waydroid/issues/1408),
  [explicación de los niveles](https://www.forasoft.com/learn/video-streaming/articles-streaming/widevine-l1-l2-l3)).
- **Netflix**: según su [ayuda oficial](https://help.netflix.com/en/node/30081), Chrome, Firefox y
  Edge en **Linux llegan a 1080p** (4K solo en Windows que cumpla requisitos, Safari en Mac y
  ChromeOS compatible). Así que con L3 ya se ve a 1080p, en un navegador de esa lista.
- **Disney+**: los navegadores de ordenador se quedan en 720p
  ([fuente](https://www.starryhope.com/chromebooks/netflix-chromebook-streaming-caps/)); el 4K es
  de las apps. Es política del servicio, no del navegador.
- **Prime Video**: en Linux, definición estándar; el HD se promete en Windows y macOS (hay un
  proyecto que lo consigue ejecutando el Brave de Windows con Wine,
  [prime-wine](https://github.com/NelloKudo/prime-wine); no lo recomendamos: está en el límite de
  las condiciones del servicio).
- Lo que sube de verdad la calidad es **ver en otro dispositivo**: Android TV/Google TV/Chromecast,
  Fire TV, televisores, Chromebook Plus (Netflix 4K), Windows (4K con PlayReady) o macOS (Safari).

Por eso, para Netflix en Linux, **un Chrome o Firefox de verdad ya da el máximo posible**; un motor
Chromium propio no daría más y podría dar menos (el servicio decide por el navegador).

## Lo que hace Brújula

1. **Reconoce los sitios con DRM** (`brujula-core/src/drm.rs`): Netflix, Disney+, Max, Prime
   Video, Hulu, Paramount+, Peacock, Apple TV, Crunchyroll, SkyShowtime, Movistar+, Filmin,
   Rakuten TV, DAZN, Atresplayer, Mitele, Discovery+, Starz, Spotify web, Tidal y Amazon
   Music, Apple Music, Deezer, MUBI y otros; en Amazon solo la parte de vídeo (`/gp/video`).
   Puedes añadir el tuyo desde la paleta de comandos («Ver este sitio con el reproductor de
   DRM») y quitarlo con la misma orden o en Preferencias → Seguridad. YouTube y Twitch no
   necesitan DRM: se ven siempre en la pestaña normal, aunque una versión anterior los dejara
   marcados. La orden los abre con el reproductor solo esa vez.
2. **Abre esas páginas solas con el reproductor**, en su misma pestaña, si está instalado. Si
   no, una nota ofrece **Instalar y ver aquí**, abrirla en un navegador con Widevine o no avisar
   de ese sitio. El reproductor guarda sus sesiones en `~/.local/share/brujula/drm-profile`, o
   en la carpeta del perfil.
3. **Si eliges otro navegador**, abre la página en él: los basados en Chromium en modo aplicación
   (`--app=<dirección>`: una ventana limpia con solo el sitio, con tu sesión de ese navegador);
   Firefox en una ventana nueva. Se elige el primero instalado que trae Widevine (Chrome,
   Edge), luego los que lo descargan la primera vez (Firefox, Vivaldi, Brave, Opera) y por
   último Chromium, que normalmente no lo trae. Se puede fijar uno en
   Preferencias → Seguridad → «Con qué se abre el DRM».
4. **Seguridad**: solo direcciones `http(s)`, pasadas como argumentos (nunca por un shell);
   dentro de un AppImage se limpia el entorno para que el otro navegador no cargue las
   bibliotecas de Brújula. En una ventana privada el botón avisa de que la página
   **no será privada** en el otro navegador.
5. `enable-encrypted-media` queda **activado** en las vistas: en una compilación de WebKit
   que tenga EME (Clear Key, o un Widevine que alguien haya conectado) funciona sin más cambios.

Se apaga en Preferencias → Seguridad → «Contenido protegido (DRM) en la pestaña».

## Camino a DRM dentro de Brújula

Ninguna es barata. Lo comprobado hasta ahora:

| Vía | Qué exige | Estado |
| --- | --- | --- |
| **WebKitGTK propio de Nodalix** (`ENABLE_ENCRYPTED_MEDIA` + `ENABLE_THUNDER`, Thunder/OpenCDM y un plugin Widevine) | Compilar WebKit entero (horas, mucha RAM). El plugin de Widevine que usa Thunder en RDK/WPE (`widevine-rdk`) carga la biblioteca de **Widevine CE** (`widevine_ce_cdm_shared`), que Google entrega **con contrato** y con identidad de dispositivo (keybox, aprovisionamiento). No es el `libwidevinecdm.so` de Chrome. ([Documentación de RDK](https://developer.rdkcentral.com/documentation/documentation/rdk_video_documentation/components/widevine-rdk/)) | **Bloqueada sin un acuerdo con Google**: sin esa biblioteca no hay qué cargar, por mucho WebKit propio que se compile. Sin verificar contra Netflix o Disney+ |
| **Motor Chromium (CEF) solo para pestañas con DRM** | Integrar CEF en la app GTK (ventana aparte o incrustada), unos 300 MB más. CEF no trae Widevine: se usa el `libwidevinecdm.so` del Chrome o Firefox del usuario (`--widevine-cdm-path`), como hacen Electron y otros | Técnicamente posible; hay que revisar los términos de Widevine de uso con un CDM copiado |
| **El camino actual** (abrir en otro navegador) | Nada | Funciona hoy |

## Reproductor de Brújula

Un [Electron de castLabs](https://github.com/castlabs/electron-releases) (la
versión con Widevine) que Brújula descarga la primera vez, desde la página de publicaciones de
castLabs, comprueba con una huella SHA-256 escrita en el código (`brujula-core/src/drm_player.rs`)
y guarda en `~/.local/share/brujula/drm-player/`. No abre ninguna ventana:

- `drm_player/embed.js` dibuja la página fuera de pantalla y deja cada imagen en un archivo en
  memoria, dentro de una carpeta que solo puede abrir tu usuario (`$XDG_RUNTIME_DIR`).
- Brújula pinta esa imagen en la pestaña (`browser/drm_pane.rs`) y le devuelve el ratón, el
  teclado, el tamaño y el volumen. Hablan por la entrada y la salida del proceso, con un objeto
  JSON por línea; lo que llega del reproductor se comprueba en `brujula-core/src/drm_embed.rs`.
- Un solo proceso sirve a todas las pestañas. Empieza con la primera y se va con la última.
- Las ventanas de inicio de sesión que abre una web se dibujan en la misma pestaña.
- Las llaves de acceso funcionan como en el resto de Brújula: el código QR lo enseña Brújula y la
  página recibe la respuesta (`drm_player/preload.js`). El origen de quien pide lo dice el motor.
- Los marcos de otro sitio comparten proceso con la página que los contiene, porque Electron no
  les pasa el ratón ni el teclado fuera de pantalla si están en otro. Un sitio sigue sin poder
  leer a otro, pero falta la capa extra de separar procesos que tiene un navegador Chromium.

Solo abre direcciones `http(s)`, con la partición persistente `persist:drm` (en una ventana
privada, una que no se guarda), así que las sesiones son suyas y hay que entrar en cada cuenta
una vez. Solo
concede los permisos de pantalla completa, de clave de contenido y de copiar al portapapeles.
Widevine lo baja y actualiza el propio reproductor (`components.whenReady()` de castLabs).

Comprobado el 2026-12-09 en un PC real con una página de sondeo EME
(`requestMediaKeySystemAccess('com.widevine.alpha')`): H.264, AAC, VP9, AV1, Opus, Vorbis y FLAC
**aceptados**; E-AC3, H.265 y MP3 **no**. Spotify web suena. Netflix, Disney+ y el resto
**sin comprobar** (hace falta una cuenta).

Por qué esta vía y no otras:

| Vía | Resultado |
| --- | --- |
| CEF con el módulo de Chrome o Zen | Widevine **carga**, pero la CEF pública no trae H.264 ni AAC (Netflix, Disney+ y Spotify los usan). Compilarla con códecs es compilar Chromium entero |
| Electron oficial | Tiene los códecs pero **no** el cargador de Widevine (`widevine-cdm-path` no existe) |
| Electron de castLabs | Widevine + códecs. Es la que se usa |

Límites: el bloqueador, las extensiones, la búsqueda en la página y el modo lectura no llegan a
estas pestañas; el sitio normal vuelve con la misma orden de la paleta. Nivel L3, sin 4K ni HDR; solo Linux x86-64; el sandbox de Chromium necesita
*user namespaces* sin privilegios (lo normal en las distribuciones actuales). La licencia de
Widevine la acepta quien lo descarga; Brújula no incluye ni redistribuye ningún módulo ni el
Electron. Ver [widevine-licencia.md](widevine-licencia.md).
