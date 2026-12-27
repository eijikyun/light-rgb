# Hallazgos y cambios importantes

Lo que se ha aprendido probando con aparatos reales, para no volver a tropezar con lo mismo. Las cifras son de diciembre de 2026. Cómo está organizado el código se explica en [ARCHITECTURE.md](ARCHITECTURE.md).

## Regla general: mandar solo lo que cambia

La RAM y las placas conservan el último color que reciben. El teclado solo conserva lo que se guarda en su memoria; lo que recibe en vivo caduca. Por eso:

- Un color fijo se envía **una sola vez**. Los efectos que sabe hacer el propio aparato, también.
- Solo se envía de forma continua lo que calcula el programa cuadro a cuadro, y se salta el cuadro que sale igual que el anterior.
- Con todas las luces quietas, el hilo de `src/rgb/engine.rs` se despierta cada 2 segundos en vez de 20 veces por segundo.

## RAM Kingston FURY DDR5 (`src/rgb/fury.rs`)

- **Escribir sin pausas estropea el estado del controlador de luces.** Se recupera apagando el equipo del todo, con el interruptor de la fuente. Se esperan 16 ms tras cada registro; con 10 ms ya rechaza datos.
- Al leer, el dato viene en el **byte alto** de la palabra. El bajo vale siempre `0x5A`.
- Mientras hace una animación propia solo contesta bien al registro 1. Para leer lo demás hay que abrir antes una escritura.
- Antes de escribir se comprueba la firma «FURY» (registros 1 a 4) y el modelo (registro 6). A un módulo que no se identifique no se le escribe.
- El bus se comparte con otros programas mediante el bloqueo `Global\Access_SMBUS.HTP.Method`.
- Admite unos 10 cambios de color por segundo y entre 4 y 9 cuadros LED a LED, según cuántos LEDs cambien.

### Tonos rosados que no estaban en la pantalla

Eran tres causas distintas:

1. **La media de la pantalla.** Un rojo en un lado y un azul en el otro dan un rosa que nadie ve. Ahora se usa el color que más destaca (`main_color`, en `src/rgb/screen.rs`).
2. **Los grises.** Se quitaba parte del blanco para avivar los colores, y eso exageraba el tinte mínimo de un fondo oscuro. Ahora un gris se queda gris.
3. **La transición.** Mezclar naranja y azul pasa por el rosa. Entre dos colores vivos distintos, la RAM se atenúa con el primero y vuelve a subir con el segundo. Hacia el blanco o entre tonos parecidos, la mezcla es directa.

## Blanco

A partes iguales de rojo, verde y azul, estos LEDs dan un blanco con mucho azul: azulado en los ventiladores y rosado en la RAM.

| Origen | Rojo | Verde | Azul |
| --- | --- | --- | --- |
| Cálculo para 6500 K, según el LED | 81–100 % | 94–100 % | 36–50 % |
| FastLED, `TypicalPixelString` | 100 % | 88 % | 55 % |
| FastLED, `TypicalLEDStrip` | 100 % | 69 % | 94 % |
| Primer ajuste a ojo, descartado: seguía azulado | 100 % | 72 % | 70 % |
| **De fábrica, teclado** | **100 %** | **90 %** | **50 %** |
| **De fábrica, RAM** | **85 %** | **100 %** | **92 %** |
| **De fábrica, ventiladores** | **100 %** | **76 %** | **50 %** |

- En los ventiladores Thermalright de este PC, 100/72/70 se veía azulado y 100/90/50, verdoso; con 100/76/50 se ve blanco, comprobado a ojo. No hay datos publicados de calibración de Thermalright.

- En la RAM Kingston FURY sobra rojo: 100/100/100 se veía rosada y 100/90/50, melocotón. El 85/100/92 sale de comparar seis blancos en el propio aparato.
- El cálculo parte de tonos y potencias típicos de LEDs WS2812B, 5050 y SK6812. No es una medida con colorímetro de estos aparatos: depende del LED y del difusor, y por eso cada aparato tiene **Ajustar el blanco**.
- `balance` (`src/rgb/mod.rs`) conserva la fuerza del color más alto, para que un azul puro no pierda la mitad de la luz.
- En «Destellos», el fondo lleva el **segundo color**. Si es violeta, unos destellos blancos se ven azulados aunque el blanco esté bien.

## Teclado AULA S75 Pro (`src/rgb/keyboard.rs`)

- USB `0C45:800A`, interfaz 3, página de uso `0xFF13`, informes de 65 bytes. **Otros modelos usan los mismos números**, así que se distinguen por el nombre. Cada uno se describe en `MODELS`: teclas, tamaño, sitio de la pantalla y si tiene tiras. Para añadir uno de la familia basta con describirlo ahí.
- **Solo el S75 Pro está probado.** El F75 Max (pantalla de 128 × 128, sin tiras) y el L99 (84 teclas, pantalla de 320 × 480) salen de open-aula y AulaToolkit. A la pantalla del L99 todavía no se le envía nada: guarda las imágenes de otra forma.
- Otros AULA, como el F75 normal, el F87 Pro o los ratones, usan órdenes distintas y harían falta aparte.
- **Al aplicar un efecto que el teclado sabe hacer, se guarda en él** y no se le envía nada más, tampoco al arrancar. Se guardan el color fijo, apagado, «Respiración», los dos arcoíris y los dibujos quietos tecla a tecla.
- **Guardar:** `0x18`, `0x13` con el efecto, `0x02` y `0xF0`. Para los dibujos se repite con `0x23` y una tabla de 576 bytes. Entre 0,4 y 1 s. Cada bloque acaba en `AA 55`. Leyendo las teclas, el color guardado sale casi exacto con el brillo en 5; por eso el brillo elegido va en el propio color.
- **En vivo:** orden `0x20`, 8 paquetes con `[LED, R, G, B]` y la orden de cierre `0x02`. Se usa para seguir la pantalla, la mascota y los efectos que calcula el programa.
- **Tiempos:** 5 ms tras cada orden y 1 ms entre paquetes. Sin ese milisegundo rechaza muchos cuadros. Admite unos 18 cuadros por segundo.
- La orden `0xF5` lee el color de cada tecla. Hay que cerrarla con `0x02`; si no, contesta que está ocupado a todo lo siguiente.
- **El color en vivo caduca.** Medido leyendo las teclas: a los 4 s sigue puesto y a los 5 s el teclado ya ha vuelto a su propio efecto. Repetirlo cada 5 s llegaba tarde y se veía como un parpadeo. Un cuadro quieto en vivo se repasa cada 2 s.
- Por lo mismo, al cerrar el programa o acabar la luz de la mascota, el teclado vuelve solo a lo que tiene guardado en unos segundos.
- **Arcoíris inesperado con el modo pantalla:** era lo que el teclado tenía guardado. Asoma si el programa se reinicia (lo hace al cerrar la ventana, para soltar memoria) o si el teclado contesta algo sin sentido, porque se dejaba sin colores 30 s. Ahora se toleran cinco errores seguidos, se reabre en 1 s y, al aplicar un efecto en vivo, se guarda debajo uno parecido y discreto.
- **Tiras de los costados:** se guardan con la misma orden `0x13`, sin cambiar el efecto de las teclas. Probado en el aparato, mirando las tiras:
  - `0x20` siete colores, `0x21` cambiante, `0x22` color fijo, `0x23` respiración, `0x24` apagadas. De `0x25` a `0x29` no hacen nada.
  - El programa oficial tiene un desplegable oculto con diez modos (corredizo, rojo, amarillo, verde, azul hielo, azul, rosa, blanco, neón y apagado), desactivado para este modelo (`sidelight="0"` en `config.xml`). Solo manda el número del modo, sin color ni brillo (función `0x433FD0` de `DeviceDriver.exe` 1.0.0.2).
  - **El color fijo no se puede pedir:** poner valores en los demás campos no lo cambia. El teclado enseña el que tiene guardado.
  - **Pero se puede elegir.** La respiración (`0x23`) empieza siempre en el mismo color y pasa al siguiente cada 4,7 s. Al apagarlas (`0x24`), el teclado guarda el color por el que iba, y `0x22` lo deja fijo. Pasar de `0x23` a `0x22` sin apagar no lo cambia.
  - Orden comprobado: fucsia, azul, turquesa, verde, naranja, blanco y rojo. El programa espera `2 + 4,7 × puesto` segundos. El rojo, a los 30,5 s, salió igual parándolo a mano que con el tiempo contado.
  - El brillo no se ha podido cambiar desde el PC. Según el manual, es Fn + Alt derecho.
- **Tira de junto a la pantalla:** no responde a esas órdenes ni a las luces en vivo. Según open-aula la lleva el propio teclado, con Fn+Z.
- En vivo hay dos LEDs más, el 110 y el 111, que no son teclas ni tiras. No se sabe dónde están. **No mandar números de LED por encima de 127:** el teclado no los comprueba y ensucia el color de otras teclas hasta el siguiente cuadro.
- **Pantalla:** 135 × 240, en RGB565. Los datos van por otra conexión (interfaz 2, página de uso `0xFF68`) en bloques de 4096 bytes: 256 de cabecera, con el número de cuadros y lo que dura cada uno en pasos de 2 ms, y los cuadros detrás. Antes se avisa con `0x18` y `0x72` y al final se cierra con `0x02`. Caben 141 cuadros de entre 30 y 500 ms.
- **La pantalla no sirve para nada en directo:** cada bloque tarda 64 ms en llegar y unos 80 en guardarse. Confirma cada uno con `01 5A 02`. Mientras recibe una imagen no se le mandan luces.
- **Envío adelantado:** si cada bloque sale mientras se guarda el anterior, bajan de 148 a 85 ms cada uno. El teclado los recibe todos en el mismo sitio, así que el que llega pisa al que se iba a guardar: la imagen queda corrida un bloque entero aunque confirme los 95. Se arregla mandando el segundo bloque dos veces y anunciando uno más. Comprobado a ojo con seis números.
- **Menos cuadros:** se juntan los seguidos que se ven iguales y se manda un máximo de 48, 80 o 140 según el ajuste **Movimiento del GIF**. La duración del GIF no cambia. Uno de 161 cuadros pasó de unos 5 minutos a 66 segundos con el ajuste rápido.
- No se conoce ninguna orden para leer la imagen que tiene, así que la anterior no se puede recuperar.
- Solo por cable. Por su receptor inalámbrico no se ha probado.
- No se le mandan órdenes que no estén documentadas y comprobadas en este modelo.

Protocolo documentado por [AulaToolkit](https://github.com/livvaa/AulaToolkit), [aula-s75-controller](https://github.com/onlyKaizz/aula-s75-controller) y [open-aula](https://github.com/paulcoding810/open-aula). El código de aquí está escrito desde cero.

## Cuántos ventiladores hay

No se puede saber de forma fiable:

- La placa envía los colores en un solo sentido y no recibe respuesta de los ventiladores.
- El chip de sensores mide giros **por conector**. Los ventiladores que comparten cable o hub cuentan como uno.

Por eso la cantidad y la colocación las pone el usuario en el lienzo, y se recuerdan.

## Tiras USB sin controlador

Una tira que solo toma corriente del USB no aparece como aparato, y el programa no puede regular su brillo. Hace falta un regulador en el cable o un controlador propio.

## Consumo con el teclado añadido

Medido el 25 de diciembre de 2026, con la mascota en la pantalla LCD y RivaTuner abierto:

- **Bandeja:** 5,1 MB y entre 0,5 y 0,8 % de un núcleo. Durante el primer minuto ocupa unos 10 MB, hasta que Windows recupera lo usado al arrancar.
- **Ventana abierta:** 165 MB y 2,5 % de un núcleo en los primeros segundos.
- **Imagen del teclado:** se carga con los puntos que enseña su pantalla. Con el tamaño de la vista previa del LCD, un GIF ocupaba casi el triple.

Repaso del 27 de diciembre de 2026, con la mascota bailando:

- **Enviar a la pantalla LCD** es casi todo el gasto: 301 trozos por cuadro, y al bailar cambian 12 cuadros por segundo (en reposo, 2 o 3). A ese ritmo cuesta un 2,2 % de un núcleo, dentro de Windows y el USB. Se probó a mandar los trozos en tandas de 32, 100 y 301 y con un solo aviso por tanda: la diferencia es menor que el ruido. Ese es el suelo mientras cambien 12 cuadros por segundo.
- **Cómo medir:** el tiempo de procesador que da Windows va a saltos de 15 ms; con tareas tan cortas, la misma prueba dio 0,8 y 6 %. Hay que contar ciclos (`QueryProcessCycleTime`).
- **JPEG, descartado:** comprimir cada cuadro cuesta unos 2 ms, casi lo mismo que se ahorraría al enviarlo, y se vería peor. No se ha probado si la pantalla lo admite.
- **La viñeta de manga** reducía las letras en cada cuadro: de 4,5 a 0,65 ms. Un cuadro bailando, ya empaquetado, cuesta 0,17 ms.
- **El sonido hay que recogerlo a tiempo:** al escuchar un solo programa, Windows guarda unos 30 ms aunque se le pida más. Recogerlo cada 80 ms parecía gastar la mitad, pero perdía el 62 % del sonido y la mascota bailaba a cámara lenta. Se recoge cada 12 ms y llega el 100 %. Escuchar gasta un 1,4 % de un núcleo. Tras tocar esto hay que pasar `no_pierde_el_compas`, con música puesta.
- **La ventana:** la interfaz ocupa unos 16 MB y 0,4 ms por cuadro. El resto de la memoria es del controlador gráfico y se devuelve al cerrarla. Sus animaciones van más despacio desde otro programa y casi se paran si está tapada.
- **Vista previa de los GIF:** los cuadros se guardan reducidos a 16 bits y en tramos; antes, uno largo podía ocupar más de 50 MB.
- **Memoria sin soltar al cerrar la ventana:** si el archivo del programa no estaba en ese momento (al compilar o actualizar), el relevo fallaba, no se repetía y quedaban unos 200 MB ocupados. Ahora espera a que vuelva y lo reintenta.

## Modo pantalla: cómo lo hacen otros

- **Hyperion** (código abierto): por defecto, cada luz enseña la media de su zona de la pantalla y tarda 150 ms en cambiar. El color dominante es una opción aparte.
- **ASUS Aura, «Adaptive Color»:** toma muestras de una zona de la pantalla que elige el usuario.
- **SignalRGB, «Screen Ambience»:** en su foro, la queja repetida es que cambia de forma brusca y piden suavizarlo.
- **Lo que fallaba aquí:** la RAM enseñaba en todos sus LED el color más llamativo, aunque fuera un detalle. Ahora cada módulo enseña una mitad de la pantalla y cada uno de sus 12 LED, una franja. Lo casi negro se queda apagado.
- **Orden de los LED de la RAM:** el primero de cada módulo está abajo, y el segundo módulo es el de la derecha.
- **Fuerza:** en los ventiladores y el teclado, ningún LED alumbra más que la luz media de su zona. En la RAM se sube el contraste, porque con el brillo al 4 % no se veía.
- **Velocidad:** los cambios tardan unos 600, 300 y 140 ms. Antes, en rápido, eran 70. A la RAM, cada color de cada LED que cambia le lleva 16 ms: por eso se saltan los cambios que casi no se notan.
- **Con el brillo muy bajo cambia el tono:** al 4 % quedan unos diez escalones por color, y redondear cada uno por separado volvía verdoso un gris. Ahora el programa aplica el brillo él mismo y busca el escalón cercano que conserva la proporción.
- **Con valores de 1 o 2 sobre 255 la RAM se ve roja:** su LED rojo ya luce y el verde y el azul casi no. Midiendo la pantalla, el color pedido era gris puro. Lo que no llega a 3 se apaga.
- **RAM más ágil** (`follow`, en `src/rgb/fury.rs`), sin tocar la pausa de 16 ms:
  - En cada tanda, cada módulo cambia los 3 LED que más difieren. Cada uno lleva su propia cola, porque la pausa es de cada módulo: no hace falta que cambien el mismo LED a la vez.
  - La tanda se elige justo antes de escribirla, con la última imagen. Las diferencias de un escalón no se mandan.
  - Sin suavizado: los colores de paso solo le hacían perder tiempo.
  - Medido: una tanda tarda 0,2 s y cambiar los 24 LED, 0,8 s. Cada registro cuesta unos 17 ms, casi todo pausa.
- **Sirenas:** si un rojo y un azul vivos se turnan al menos cuatro veces en 3 s, las luces hacen de sirena. El naranja no cuenta, para no confundirla con el fuego. Se descuenta el color fijo de fondo: con un 30 % de la pantalla en azul, el rojo del parpadeo nunca ganaba y la sirena se cortaba. Se apaga 4 s después del último destello.
- **Rayos:** un salto grande de luz en una escena oscura da un destello blanco en los ventiladores y el teclado. La RAM es demasiado lenta para eso.
- **Lluvia (en pruebas):** por la imagen sola no se reconoce, porque se leen unos cientos de puntos y a ese tamaño las gotas desaparecen. Ahora hacen falta dos cosas a la vez, con algo a pantalla completa: una escena gris y sin mucha luz, y un ruido continuo de fondo durante 4 s. Solo está probado con sonidos e imágenes sintéticos.
- **Interruptores:** sirenas, rayos, lluvia y música se guardan en `rgb_detect` y se aplican al momento. Excluir un aparato en Global no se guarda aparte: excluido es el que tiene otro efecto.

## Música: luces y mascota a compás (`src/music.rs`)

- **Qué suena:** Windows dice qué reproductor está en marcha, el título y quién canta. Solo cuentan los reproductores conocidos: Spotify, Deezer, YouTube Music, Tidal, SoundCloud, Apple Music y otros (`PLAYERS` y `SITES`). En un navegador hace falta ver la página de música; una vez vista, vale aunque se cambie de pestaña. Si lo que suena está en otra página, como YouTube o Twitch, no cuenta.
- **El sonido** se toma solo del programa que pone la música (captura de un proceso, de Windows 10 2004 en adelante), así que Discord o un juego no estropean el ritmo. Medido: con música en Brave, los demás programas dan silencio absoluto. Un navegador pone todas sus pestañas en el mismo proceso: esas no se pueden separar. Si no se sabe qué programa es, se escucha la mezcla de los altavoces; la lluvia siempre usa esa mezcla. No se usa el micrófono y nada se guarda ni se envía.
- **Ritmo:** se marcan los sonidos que aparecen de golpe y se busca cada cuánto se repiten, entre 65 y 190 por minuto. Lo que costó:
  - Midiendo solo los últimos 8 s, el ritmo saltaba entre 81, 101, 121 y 152 con una canción de 101. Se suman los resultados anteriores y el ritmo que ya se sigue se queda mientras otro no encaje un 25 % mejor.
  - **Canciones rápidas:** probado con una de 179 golpes por minuto y otra de 155, empezando en unos 40 momentos distintos. Antes se atascaba en 120, por preferir ese ritmo. Ahora se comparan también compases enteros (hasta 14 s de memoria), entre 85 y 185 no se prefiere ninguno, y se cuenta el doble si los golpes de en medio son igual de fuertes. Al cambiar de canción se empieza de cero.
  - Para afinarlo, `graba_golpes` guarda la curva de golpes de lo que suena (no el sonido) y `repite_golpes` la repite desde varios momentos.
  - Los graves se comparan aparte. Mezclado todo, un bombo que cae donde antes hubo un platillo parecía el mismo golpe.
  - Con golpes sintéticos de 84 a 174 por minuto, el error es de menos de 45 ms. A veces cuenta uno de cada dos: sigue yendo a compás.
  - Tarda unos 5 s en encontrar el ritmo de una canción nueva.
- **Luces:** los ventiladores enseñan los graves abajo y los agudos arriba, el teclado hace de ecualizador y en la RAM el ritmo lo lleva el brillo, que es un solo dato; sus colores cambian cada 16 golpes, porque es lenta. Cada canción tiene su tono, sacado del título.
- **Con algo a pantalla completa manda la pantalla**, aunque haya música. En la mascota mandan las expresiones del juego.
- **Animaciones a compás:** los GIF musicales están dibujados a 120 golpes por minuto (500 ms cada uno, 16 golpes). El programa no los pasa con el reloj, sino con los golpes de la canción, y se adelanta 80 ms, que es lo que tarda en verse un cuadro en la pantalla LCD. Un GIF propio en una acción de tipo música va igual.
- **Canciones japonesas:** se reconocen por la escritura o por una lista de artistas y series. Un título solo con caracteres chinos también cuenta como japonés: sin más datos no se distinguen.
- **Viñetas** (`ui/assets/manga/`): ワクワク «qué emoción», ノリノリ «con todo el ritmo», ドキドキ «el corazón a mil» y サイコー «lo mejor». Las letras se dibujan a brochazos con `generar.py`, sin ninguna fuente. Salen arriba, a un lado, para no tapar la cara: 4 s al empezar la canción y cada 26 s.
- **Mascotas ya guardadas:** al abrir esta versión reciben una sola vez sus expresiones musicales (`music_added`). Si se borran, no vuelven.
