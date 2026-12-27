<p align="center">
  <img src="assets/github-banner.jpg" alt="Light RGB Banner" width="100%" />
</p>

# Light RGB

**Unos 5 MB de memoria y un 1 % de un núcleo en segundo plano, con la pantalla LCD en marcha.** Aplicación nativa de escritorio para Windows escrita por completo en Rust, con interfaz en [egui](https://github.com/emilk/egui) y sin navegador web, para controlar pantallas LCD USB de enfriamiento líquido, iluminación RGB de memoria RAM DDR5, ventiladores ARGB de placa base y una mascota interactiva con inteligencia artificial.

Nació para reemplazar varios programas pesados en segundo plano con una sola herramienta ligera, sin procesos innecesarios y con control directo sobre el hardware.

## Rendimiento

Medido en un mismo PC, con una mascota animada en la pantalla LCD:

| | Antes de optimizar | Ahora |
| --- | --- | --- |
| Memoria en la bandeja | 231 MB | **5 MB** |
| Procesador en la bandeja | 8,0 % de un núcleo | **1 % de un núcleo** (menos del 0,1 % del procesador) |
| Memoria con la ventana abierta | 232 MB | 165 MB |
| Procesador con la ventana abierta | 7,4 % de un núcleo | 1,8 % de un núcleo |
| Enviar una imagen a la pantalla LCD | 80 ms | 43 ms |
| Ejecutable | 14,8 MB | 14,1 MB, un solo archivo |

Cómo se consigue:

- **La ventana solo existe mientras se ve.** Al cerrarla se destruye junto con el motor gráfico, y a los pocos segundos una copia limpia del programa sigue con el trabajo desde la bandeja.
- **Habla con la pantalla sin intermediarios.** Entrega a Windows los trozos de cada imagen en tandas de 32, en vez de esperar uno a uno los 301.
- **Suelta lo que no usa.** La librería que controla la RAM se cierra después de aplicar los colores al arrancar.
- **Un cuadro que no cambia no se dibuja ni se envía de nuevo**, salvo un aviso cada segundo y medio para que la pantalla no se apague.
- **Las animaciones se guardan al tamaño y con los colores que muestra la pantalla**, y solo la que está en uso.
- **El mini monitor pide a Windows la imagen ya reducida**, en vez de copiar el monitor entero en cada cuadro.

### Comparación con otros programas

| | Light RGB | [OpenRGB](https://openrgb.org) | [SignalRGB](https://signalrgb.com) |
| --- | --- | --- | --- |
| Memoria en segundo plano | 5 MB, medido | Menos de 20 MB, según [un análisis](https://www.s-config.com/corsair-bad-at-software/) | 350 – 400 MB al arrancar, según [un usuario](https://forum.signalrgb.com/t/signal-still-has-a-big-memory-leak-issue/8990); 400 – 1200 MB es normal, según una respuesta en ese mismo hilo |
| Procesador | 1 % de un núcleo, medido | Menos del 1 % en total, según [una comparativa](https://aurasync.net/openrgb-vs-signalrgb/) | Del 10 al 32 %, en [quejas de usuarios](https://forum.signalrgb.com/t/high-cpu-usage-from-qtwebengine-signal/3132) de 2024 |
| Dispositivos compatibles | Pocos: RAM Kingston FURY DDR5, placas MSI, ASUS, Gigabyte y ASRock, el teclado AULA S75 Pro y una pantalla LCD | Muchos, de muchas marcas | Más de 6000, según su web |
| Mascota con IA para pantalla LCD | Sí | No figura entre sus funciones | No figura entre sus funciones |
| Sistemas | Windows | Windows, Linux y macOS | Windows y Linux (beta) |
| Código | Abierto (GPL-3.0) | Abierto (GPL) | Cerrado, con versión de pago |

**Solo las cifras de Light RGB están medidas por este proyecto.** Las demás son de terceros, en otros equipos, con otras versiones y otros efectos: sirven de orientación, no como prueba en igualdad de condiciones. Si necesitas compatibilidad con muchos dispositivos, OpenRGB también es muy ligero y cubre muchos más.

<details>
<summary>Cómo se midió</summary>

Windows 11, Ryzen 5 9600X (6 núcleos, 12 hilos) y GeForce RTX 5060, el 25 de diciembre de 2026. Memoria privada del proceso y uso de procesador durante 8 segundos por medida; la versión actual se midió 15 segundos en la bandeja, contando ciclos de procesador. Como referencia, un programa sencillo de Windows (el Mapa de caracteres) ocupa 4,6 MB en el mismo equipo. La pantalla LCD de 240×320 mostraba una mascota con GIF.

RivaTuner Statistics Server estaba abierto. Añade unos 50 MB a cualquier programa que cargue OpenGL, así que esos 50 MB están en todas las cifras menos en las de la bandeja de la versión actual, que ya no lo carga. Sin RivaTuner, la versión anterior habría usado unos 180 MB en la bandeja.

La memoria con la ventana abierta depende sobre todo del controlador gráfico. Los videos usan `ffmpeg`, que es un proceso aparte y no está incluido.

</details>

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
- **Teclado AULA S75 Pro** por cable, tecla a tecla. Los efectos que sabe hacer él solo se guardan en su memoria al aplicarlos y siguen con el programa cerrado; los demás se envían en vivo. También se le puede guardar una imagen o un GIF en su pantalla y elegir el efecto o uno de los siete colores de las tiras de los costados. La pantalla sale en el dibujo del teclado: al pulsarla se acerca y aparecen sus controles. También reconoce los modelos **F75 Max** y **L99**, aún sin probar en uno de verdad. El protocolo lo documentaron [AulaToolkit](https://github.com/livvaa/AulaToolkit) y [aula-s75-controller](https://github.com/onlyKaizz/aula-s75-controller); aquí está escrito desde cero.
- **¿Falta tu componente?** El botón **Sugerir un componente** prepara el aviso en GitHub con los datos USB del aparato que elijas. No se publica hasta que lo confirmas tú.
- **Blanco calibrado** a luz de día según los datos típicos de estos LEDs, para que no salga azulado o rosado, y ajustable a ojo en cada aparato.
- 17 efectos con icono propio, entre ellos el **giro de la luz alrededor de los ventiladores**, fuego, aurora, tormenta y latido.
- **Creador de efectos LED a LED**: un plano con todos los LEDs para pintarlos con pincel, relleno o degradado y ponerlos en movimiento, con los ventiladores colocados como en tu caja. También se pueden crear a partir de una paleta de hasta ocho colores.
- **Global**: el mismo color o animación en todo el RGB a la vez.
- Modo **Pantalla**: las luces siguen los colores del monitor principal, también en los juegos. La RAM, que lleva un solo color, muestra el que más destaca. Leer la pantalla cuesta 0,15 ms porque la reduce la tarjeta gráfica. Mientras está puesto, el programa ocupa unos 65 MB más.
- **Dentro del modo pantalla** se elige qué aparatos no la siguen y qué reconoce: sirenas, rayos, lluvia (en pruebas) y música. Con un reproductor sonando, las luces van con el sonido.
- **La mascota puede controlar las luces**: cada expresión trae su color y su efecto, y se elige qué aparatos no debe tocar.
- **Repertorio por juego**: con Minecraft, Fortnite, Geometry Dash o ARC Raiders abiertos, las mascotas de ojos van cambiando entre 24 animaciones propias. Cada expresión se puede apagar sin borrarla.
- **La mascota baila**: sigue el ritmo de lo que suene en YouTube Music, Spotify y otros reproductores, con expresiones musicales propias. Con canciones japonesas saca carteles de cómic en kanji. Se escucha lo que sale por los altavoces, no el micrófono, y nada se guarda ni se envía.
- Los efectos animados usan entre un 0,2 y un 0,5 % de un núcleo. Funcionan LED a LED en placas MSI y en el teclado; la RAM usa sus propias animaciones, salvo «Carga», «Latido», «Vaivén» y los dibujos, que también van LED a LED, y las demás marcas, el efecto propio más parecido.
- Vista previa fiel por componente con zonas LED mapeadas en tiempo real, sin gastar en dibujarla cuando la ventana está cerrada.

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
- `src/protocol.rs` y `src/hid.rs`: protocolo USB para paneles LCD en RGB565.
- `src/media.rs`: procesamiento de imágenes, GIFs, video y captura de monitor con cursor en vivo.
- `src/pet.rs`: motor de animaciones orgánicas, sprites personalizados, detección de ventanas y cliente de IA.
- `src/rgb/`: controladores nativos para RAM DDR5, placas base y teclado por USB HID, efectos y color según la pantalla.
- `ui/assets/icons/`: iconos SVG de los efectos y los aparatos.
- `src/voice.rs` y `src/tts.rs`: tecla para hablar, transcripción y voz de la mascota.
- `src/calendar.rs`: conexión con Google Calendar.
- `src/vdd.rs`: gestión de monitor secundario virtual.
- `ui/assets/sprites/`: animaciones de ejemplo para la mascota.

Más detalle en [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Lo aprendido al probar con aparatos reales está en [docs/HALLAZGOS.md](docs/HALLAZGOS.md).

## Licencia

Light RGB es software libre: © 2026 eijikyun, con licencia [GPL-3.0 o posterior](LICENSE). Puedes usarlo, estudiarlo, cambiarlo y compartirlo. Si repartes una versión modificada, tiene que llevar la misma licencia y su código.

No entran en ella y conservan la suya:

- `assets/SmbusPIIX4.bin`, de [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) (LGPL-2.1).
- La letra Audiowide, en `branding/fonts` (SIL Open Font License).
- Las marcas, los nombres de juegos y las fotos de producto, que son de sus dueños.
