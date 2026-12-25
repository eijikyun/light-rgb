# Hallazgos y cambios importantes

Lo que se ha aprendido probando con aparatos reales, para no volver a tropezar con lo mismo. Las cifras son de diciembre de 2026. Cómo está organizado el código se explica en [ARCHITECTURE.md](ARCHITECTURE.md).

## Regla general: mandar solo lo que cambia

La RAM y las placas conservan el último color que reciben; el teclado, en vivo, no (se explica más abajo). Por eso:

- Un color fijo se envía **una sola vez**, salvo al teclado. Los efectos que sabe hacer el propio aparato, también.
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
| **Valor de fábrica del programa** | **100 %** | **90 %** | **50 %** |

- El cálculo parte de tonos y potencias típicos de LEDs WS2812B, 5050 y SK6812. No es una medida con colorímetro de estos aparatos: depende del LED y del difusor, y por eso cada aparato tiene **Ajustar el blanco**.
- `balance` (`src/rgb/mod.rs`) conserva la fuerza del color más alto, para que un azul puro no pierda la mitad de la luz.
- En «Destellos», el fondo lleva el **segundo color**. Si es violeta, unos destellos blancos se ven azulados aunque el blanco esté bien.

## Teclado AULA S75 Pro (`src/rgb/keyboard.rs`)

- USB `0C45:800A`, interfaz 3, página de uso `0xFF13`, informes de 65 bytes. **Otros modelos usan los mismos números**, así que también se comprueba el nombre `AULA-S75Pro`.
- Se usa la orden en vivo `0x20`: 8 paquetes con `[LED, R, G, B]` y la orden de cierre `0x02`. No guarda nada en el teclado.
- **Tiempos:** 5 ms tras cada orden y 1 ms entre paquetes. Sin ese milisegundo rechaza muchos cuadros. Admite unos 18 cuadros por segundo.
- La orden `0xF5` lee el color de cada tecla. Hay que cerrarla con `0x02`; si no, contesta que está ocupado a todo lo siguiente.
- **El color en vivo caduca.** Medido leyendo las teclas: a los 4 s sigue puesto y a los 5 s el teclado ya ha vuelto a su propio efecto. Repetirlo cada 5 s llegaba tarde y se veía como un parpadeo. Ahora un color quieto se repasa cada 2 s, un solo cuadro.
- Por lo mismo, al cerrar el programa el teclado vuelve solo a su efecto en unos segundos.
- Guardar el color dentro del teclado evitaría el repaso, pero escribiría en su memoria y borraría el efecto que tenga el usuario. No se hace.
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
