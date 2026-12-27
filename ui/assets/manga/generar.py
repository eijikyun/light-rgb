"""Dibuja las letras de onomatopeya de manga que saca la mascota con la música: `python generar.py`.

Cada katakana es una lista de brochazos rectos, sin ninguna fuente: arranque grueso, final más fino y vetas de pincel seco.
"""
from pathlib import Path

import numpy as np
from PIL import Image

LADO, FINO = 150, 4  # tamaño final y cuántas veces mayor se traza
GRUESO = 1.4  # se ven a unos 60 puntos de alto: finas no se leerían
# (x, y) del arranque, (x, y) del final y grosor en cada punta; la letra ocupa de 0 a 1.
LETRAS = {
    "wa": [(.13, .12, .10, .46, .16, .10), (.08, .17, .92, .10, .15, .13), (.88, .07, .40, .98, .17, .09)],
    "ku": [(.42, .02, .10, .50, .16, .08), (.30, .23, .92, .16, .14, .13), (.88, .13, .34, .98, .17, .09)],
    "no": [(.80, .03, .22, .98, .19, .09)],
    "ri": [(.24, .10, .22, .60, .17, .10), (.76, .03, .50, .98, .19, .09)],
    "do": [(.28, .02, .28, .98, .19, .12), (.30, .36, .74, .60, .16, .09), (.64, .06, .70, .28, .11, .06), (.86, .01, .92, .23, .11, .06)],
    "ki": [(.12, .32, .86, .19, .14, .12), (.05, .62, .95, .47, .15, .13), (.42, .02, .60, .98, .18, .10)],
    "sa": [(.02, .33, .98, .25, .15, .13), (.28, .08, .30, .60, .16, .10), (.72, .02, .46, .98, .18, .09)],
    "i": [(.86, .03, .10, .56, .17, .08), (.56, .34, .55, .98, .18, .11)],
    "ko": [(.10, .18, .92, .13, .15, .14), (.86, .10, .84, .92, .17, .12), (.06, .88, .92, .84, .14, .13)],
    "larga": [(.02, .52, .98, .46, .19, .12)],  # la raya que alarga la vocal
}


def ruido(azar, n, suave):
    """Valores entre -1 y 1 que cambian poco a poco."""
    return np.interp(np.linspace(0, 1, n), np.linspace(0, 1, suave), azar.uniform(-1, 1, suave))


def brochazo(tinta, trazo, azar):
    n = tinta.shape[0]
    m = n * 0.11  # margen, para que la inclinación no la corte
    incl = lambda x, y: (x + 0.13 * (0.5 - y)) * (n - 2 * m) + m
    x0, y0, x1, y1, g0, g1 = trazo
    a, b = np.array([incl(x0, y0), y0 * (n - 2 * m) + m]), np.array([incl(x1, y1), y1 * (n - 2 * m) + m])
    largo = np.hypot(*(b - a))
    d = (b - a) / largo
    Y, X = np.mgrid[0:n, 0:n]
    t = ((X - a[0]) * d[0] + (Y - a[1]) * d[1]) / largo
    s = -(X - a[0]) * d[1] + (Y - a[1]) * d[0]
    ancho = GRUESO * (g0 + (g1 - g0) * np.clip(t, 0, 1)) * (n - 2 * m) / 2
    carril = s / ancho  # -1 a 1 de lado a lado del pincel
    i = np.clip(((carril + 1) / 2 * 199).astype(int), 0, 199)
    j = np.clip((t * 299).astype(int), 0, 299)
    borde = 1 + 0.06 * ruido(azar, 300, 26)[j]
    # El pincel se apoya con un pegote redondo y se levanta deshilachado
    empieza = -0.035 + 0.05 * carril**4 + 0.02 * ruido(azar, 200, 9)[i]
    acaba = 1 + 0.035 * ruido(azar, 200, 40)[i]
    pegote = 0.1 * np.exp(-((t - 0.03) / 0.045) ** 2)
    dentro = (np.abs(carril) < borde + pegote) & (t > empieza) & (t < acaba)
    # Vetas: pelos sin tinta que recorren parte del trazo
    for _ in range(11):
        c, fina = azar.uniform(-0.85, 0.85), azar.uniform(0.012, 0.045)
        desde = azar.uniform(0.12, 0.7)
        hasta = desde + azar.uniform(0.15, 0.55)
        punta = np.clip(np.minimum(t - desde, hasta - t) * 12, 0, 1)
        dentro &= ~(np.abs(carril - c - 0.03 * (t - 0.5)) < fina * punta)
    tinta[dentro] = 255


for k, (nombre, trazos) in enumerate(LETRAS.items()):
    azar = np.random.default_rng(40 + k)
    tinta = np.zeros((LADO * FINO, LADO * FINO), np.uint8)
    for trazo in trazos:
        brochazo(tinta, trazo, azar)
    img = Image.fromarray(tinta).resize((LADO, LADO), Image.Resampling.BOX).quantize(16)
    img.save(Path(__file__).parent / f"{nombre}.png", optimize=True)
