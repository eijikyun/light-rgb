# Arquitectura de Light RGB

## Qué hace

Es una aplicación de escritorio para Windows, hecha por completo en Rust. La ventana se dibuja con egui, sin HTML ni navegador. Controla:

- una pantalla LCD USB de refrigeración líquida (imagen, GIF, video, mini monitor o mascota);
- las luces de la memoria RAM DDR5 y de la placa base;
- una mascota con chat de inteligencia artificial, voz y Google Calendar (opcionales).

## Piezas y comunicación

```mermaid
flowchart TB
    subgraph UI["Ventana (src/ui/)"]
        vistas["mod.rs, lcd.rs, rgb.rs,<br/>pet.rs, settings.rs"]
        tray["tray.rs<br/>icono de la bandeja"]
    end

    subgraph RUST["Lógica (src/)"]
        main["backend.rs<br/>estado y trabajo en segundo plano"]
        lcd["media.rs y pet.rs<br/>preparan los cuadros"]
        proto["protocol.rs"]
        rgb["rgb/"]
        voz["voice.rs y tts.rs"]
        cal["calendar.rs"]
        vdd["vdd.rs"]
        cfg["config.rs"]
    end

    subgraph HW["Dispositivos"]
        pantalla["Pantalla LCD USB<br/>0416:5302"]
        ram["RAM DDR5 RGB"]
        placa["Placa base ARGB<br/>MSI, ASUS, Gigabyte, ASRock"]
        mic["Micrófono"]
        altavoz["Altavoces"]
    end

    subgraph EXT["Fuera de la aplicación"]
        ffmpeg["ffmpeg"]
        ia["APIs de IA"]
        google["Google Calendar"]
        perfil["profile.json"]
        monitor["Monitor virtual<br/>de Windows"]
    end

    vistas -- "llamadas a métodos" --> main
    main -- "eventos (UiEvent)" --> vistas
    tray --> main
    main --> lcd
    lcd --> proto
    proto -- "USB HID (src/hid.rs)" --> pantalla
    lcd -- "solo video" --> ffmpeg
    main --> rgb
    rgb -- "SMBus (PawnIO)" --> ram
    rgb -- "USB HID (hidapi)" --> placa
    main --> voz
    mic -- "audio (cpal)" --> voz
    voz -- "HTTPS" --> ia
    voz -- "voz de Windows o de la API" --> altavoz
    lcd -- "chat, HTTPS" --> ia
    main --> cal
    cal -- "HTTPS y OAuth" --> google
    main --> cfg
    cfg --> perfil
    main --> vdd
    vdd -- "PowerShell y pnputil" --> monitor
```

La ventana no toca el hardware. Pide el trabajo a `backend.rs`, que lo hace en otros hilos para que la ventana no se congele. Cuando hay algo que contar, `backend.rs` envía un `UiEvent` y la ventana se actualiza.

`backend.rs` no depende de que la ventana esté abierta. Por eso la mascota, la tecla para hablar y los avisos del calendario siguen funcionando desde la bandeja.

## Carpetas y archivos importantes

| Ruta | Para qué sirve |
| --- | --- |
| `src/main.rs` | Punto de entrada. Solo llama a `light_rgb::run()`. |
| `src/lib.rs` | Reúne los módulos en una biblioteca, para poder probarlos sin permisos de administrador. |
| `src/ui/` | La ventana. `mod.rs` es el marco, `theme.rs` los colores y letras, `widgets.rs` los botones e iconos, `images.rs` las imágenes y `tests.rs` las pruebas. |
| `src/backend.rs` | Estado, hilo de la pantalla, perfiles, chat y avisos. |
| `src/system.rs` | Instancia única, inicio con Windows, traer la ventana al frente y relevo de proceso. |
| `src/lcd_guard.rs` | Pausa la pantalla cuando falla durante un juego. |
| `src/protocol.rs` | Abre la pantalla, hace el saludo inicial y convierte las imágenes a paquetes (RGB565). |
| `src/hid.rs` | Encuentra la pantalla en Windows y le escribe los paquetes, en tandas de 32 trozos. |
| `src/media.rs` | Imágenes, GIF, video y captura de monitor. |
| `src/pet.rs` | Animaciones de la mascota, detección de programas abiertos y chat con IA. |
| `src/ui/canvas.rs` | Lienzo para pintar efectos LED a LED. |
| `src/rgb/` | Un controlador por fabricante. `mod.rs` los reúne, `fury.rs` maneja la RAM y `keyboard.rs`, el teclado AULA S75 Pro. |
| `src/rgb/engine.rs` | Hilo que habla con los aparatos RGB. Envía los efectos animados cuadro a cuadro y duerme si no hay ninguno. |
| `src/music.rs` | Qué canción suena, su ritmo y la fuerza de cada franja del sonido. Lo usan las luces y la mascota. |
| `src/rgb/effects.rs` | Color de cada LED en cada instante. Lo usan tanto las luces como la vista previa. |
| `src/rgb/screen.rs` | Lee los colores de la pantalla, ya reducida por la tarjeta gráfica. |
| `src/voice.rs` | Tecla para hablar, grabación, transcripción y petición de voz a la API. |
| `src/tts.rs` | Voz de Windows y reproducción del audio. |
| `src/calendar.rs` | Conexión con Google Calendar. |
| `src/config.rs` | Guarda y carga preferencias en `%APPDATA%\LightRGB\profile.json`. |
| `src/vdd.rs` | Instala y activa el monitor secundario virtual. |
| `ui/assets/sprites/` | Animaciones de ejemplo de la mascota. Los perfiles guardan la ruta de estos archivos: si se mueven, hay que volver a elegirlos. |
| `assets/` | `SmbusPIIX4.bin` (módulo de PawnIO que se incluye dentro del ejecutable), fotos de la RAM y los ventiladores (`hw/`) y la imagen del README. |
| `branding/` | Manual de marca, logotipos, colores y la tipografía del título. |
| `icons/` | Icono de la aplicación. |

## Recorrido de una orden

Ejemplo: cambiar el color de la RAM.

1. Eliges color y efecto en la ventana.
2. `src/ui/rgb.rs` llama a `apply_rgb`, en `src/backend.rs`, con los dispositivos y el color.
3. `apply_rgb` pone la orden en una cola. Un hilo aparte las atiende de una en una.
4. El hilo de `src/rgb/engine.rs` recibe la orden. Si el efecto es animado y el aparato admite un color por LED, lo dibuja él; si no, sigue con el paso 5. La RAM pasa de un color fijo a otro poco a poco, y cada color se corrige con el blanco ajustado para ese aparato.
5. `apply_to_device`, en `src/rgb/mod.rs`, elige el controlador según el identificador (la RAM es `fury:smbus`).
6. `src/rgb/fury.rs` usa `PawnIOLib.dll` para escribir en los módulos por SMBus.
7. Si sale bien, guarda el ajuste en `profile.json` y envía un aviso a la ventana.

Las órdenes de la pantalla (`apply_lcd`) son parecidas, con una diferencia: `backend.rs` arranca un único hilo que sigue enviando cuadros a la pantalla. Una orden nueva detiene el hilo anterior. Se envían como mucho 12 cuadros por segundo. Si falla la conexión USB, el hilo reintenta cada vez más despacio (de 1 a 30 segundos) y lo anota en el registro de actividad.

Si la pantalla falla tres veces seguidas con un juego conocido abierto, `src/lcd_guard.rs` la desactiva en Windows y la vuelve a activar unos 10 segundos después de cerrar el juego. Mientras tanto existe el archivo `lcd-en-pausa` junto a `profile.json`; si la aplicación se cierra antes, la reactiva la próxima vez que se abra.

Al abrir la aplicación se vuelve a aplicar lo guardado. Cerrar la ventana la destruye y deja el programa en la bandeja; para salir se usa **Salir** en el icono de la bandeja.

## Cómo gasta poco en la bandeja

`run_app`, en `src/ui/mod.rs`, alterna dos estados: con ventana (`InWindow`, dibujada por eframe) y sin ella (`InTray`, que solo espera avisos). Los datos de la aplicación (`App`) pasan de un estado al otro; las imágenes, las letras y el motor gráfico no.

El controlador gráfico no devuelve toda su memoria al cerrar la ventana. Por eso, 10 segundos después y si no hay nada a medias, el programa arranca una copia de sí mismo con `--minimized --relay`, le pasa el registro, el chat y lo elegido en la ventana (`Session`) y se cierra. La pantalla LCD se reconecta en ese momento. OpenGL se enlaza con carga diferida (`build.rs`), así que la copia nueva no lo carga hasta que se abre la ventana.

`PawnIOLib.dll` carga una copia del núcleo de Windows que ocupa 6 MB. Por eso, tras aplicar los colores guardados al arrancar, `fury::release` la cierra; se vuelve a abrir sola cuando hace falta.

A la RAM le habla un hilo propio que solo guarda el último encargo, con 16 ms de pausa entre registros, y solo le escribe lo que cambia. **No se debe escribir más rápido ni en un módulo que no se identifique**: el controlador puede quedar en mal estado. Si pasa, se recupera apagando el PC del todo. La prueba `la_ram_guarda_lo_que_se_le_dibuja` dibuja, relee cada LED y vigila que el módulo siga identificándose.

## Ejecutar, compilar y distribuir

Se necesita Windows 10 u 11 de 64 bits y Rust con Cargo. Para usar todo, además [PawnIO](https://pawnio.eu/) (RAM) y `ffmpeg` en el `PATH` (video).

La aplicación pide permisos de administrador, así que para ejecutarla desde el código hay que abrir la terminal como administrador:

```powershell
cargo run --release
```

Para compilar:

```powershell
cargo build --release
```

El resultado es `target\release\lcd-rgb-ctl.exe`. La ventana, las fotos y el icono van dentro; no hace falta copiar nada más.

Para probar sin tocar el hardware ni la configuración guardada:

```powershell
cargo test --lib
```

Estas pruebas también dibujan cada vista en `target\ui-preview`.

Las credenciales de Google Calendar se pueden pasar al compilar; los pasos están en el [README](../README.md).

**Distribución:** no hay instalador; se reparte el ejecutable. Al escribir este documento no había publicaciones (releases) ni etiquetas en el repositorio, ni un proceso automático de publicación. La forma comprobada de obtener la aplicación es compilarla.
