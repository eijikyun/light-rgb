<p align="center">
  <img src="assets/github-banner.jpg" alt="Light RGB Banner" width="100%" />
</p>

# Light RGB

Aplicación nativa de escritorio para Windows escrita por completo en Rust, con interfaz en [egui](https://github.com/emilk/egui) y sin navegador web, para controlar pantallas LCD USB de enfriamiento líquido, iluminación RGB de memoria RAM DDR5, ventiladores ARGB de placa base y una mascota interactiva con inteligencia artificial.

Nació para reemplazar varios programas pesados en segundo plano con una sola herramienta ligera, sin procesos innecesarios y con control directo sobre el hardware.

## Qué incluye

### Pantalla CPU por USB
- Soporte para imágenes fijas, GIFs animados con sincronización a tiempo real y videos mediante `ffmpeg`.
- Modo **Mini monitor** con captura en vivo, cursor del ratón dibujado en pantalla y opción para crear un monitor secundario virtual.
- Edición directa sobre la vista previa (**Editar / Salir**) para mover, acercar y ajustar el encuadre sin cortar la imagen en el panel físico.
- Orientación persistente (`0°`, `90°`, `180°` y `270°`) y envío inteligente que evita saturar el bus USB cuando la imagen no cambia.

### Mascotas para pantalla
- Cabeza de gatito animada con transiciones suaves que siempre regresan a su posición de descanso.
- Detección automática de juegos y programas abiertos, por ejemplo Minecraft, para cambiar de animación al instante.
- Personalización completa con sprites propios en GIF o PNG para cada emoción o programa activo, más ajuste de posición y tamaño desde **Editar**.
- Chat con inteligencia artificial exclusivamente por API, compatible con OpenRouter, NanoGPT, OpenAI, Google Gemini, Groq, DeepSeek, xAI y cualquier endpoint compatible con OpenAI.
- Integración opcional con Google Calendar mediante inicio de sesión en el navegador para crear eventos, consultar la agenda y avisar antes de cada cita.

### Iluminación RGB nativa
- Control directo de módulos DDR5 RGB sobre SMBus mediante el controlador firmado PawnIO, con lectura del estado actual del hardware al abrir la app.
- Soporte multi-fabricante por USB HID para cabeceras ARGB de placa base.
- Vista previa fiel por componente con zonas LED mapeadas en tiempo real y consumo nulo cuando la ventana está en la bandeja del sistema.

## Requisitos para compilar

- Windows 10 u 11 de 64 bits
- [Rust](https://rustup.rs/) con Cargo
- `ffmpeg` en el `PATH` para reproducción de video
- [PawnIO](https://pawnio.eu/) para acceso seguro al bus SMBus de la memoria RAM

## Compilación

```powershell
cargo build --release
```

El ejecutable final se genera en `target\release\lcd-rgb-ctl.exe` con manifiesto de administrador, bloqueo de instancia única e inicio opcional con Windows en segundo plano.

### Pruebas

```powershell
cargo test --lib
```

No tocan el hardware ni tu configuración. También dibujan cada vista en `target\ui-preview`.

## Google Calendar (opcional)

La integración con Google Calendar usa OAuth 2.0 de escritorio con redirección local, de modo que cada usuario conecta su propia cuenta desde el botón **Conectar con Google** en **Ajustes**.

Para no subir credenciales al repositorio, cada persona que compile el proyecto desde el código fuente puede crear un ID de cliente de OAuth 2.0 (tipo **Aplicación de escritorio**) en Google Cloud Console con la **Google Calendar API** habilitada y pasarlo al compilar:

```powershell
$env:LIGHT_RGB_GOOGLE_CLIENT_ID="tu-client-id.apps.googleusercontent.com"
$env:LIGHT_RGB_GOOGLE_CLIENT_SECRET="tu-client-secret" # opcional
cargo build --release
```

Cuando la app se compila con estas variables, los campos de credenciales se ocultan automáticamente y en la interfaz solo aparece el botón **Conectar con Google**.

Si prefieres compilar sin variables de entorno, puedes introducir tu **Client ID** una sola vez desde **Ajustes → Mascotas · Google Calendar → Configuración avanzada**.

## Estructura del proyecto

- `src/ui/`: ventana dibujada con egui (pantalla, RGB, mascota, ajustes y bandeja).
- `src/backend.rs`: estado de la aplicación y trabajo en segundo plano.
- `src/protocol.rs`: protocolo USB para paneles LCD en RGB565.
- `src/media.rs`: procesamiento de imágenes, GIFs, video y captura de monitor con cursor en vivo.
- `src/pet.rs`: motor de animaciones orgánicas, sprites personalizados, detección de ventanas y cliente de IA.
- `src/rgb/`: controladores nativos para RAM DDR5 y placas base por USB HID.
- `src/voice.rs` y `src/tts.rs`: tecla para hablar, transcripción y voz de la mascota.
- `src/calendar.rs`: conexión con Google Calendar.
- `src/vdd.rs`: gestión de monitor secundario virtual.
- `ui/assets/sprites/`: animaciones de ejemplo para la mascota.

Más detalle en [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).
