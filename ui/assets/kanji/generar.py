"""Dibuja los carteles de cómic japonés que saca la mascota con la música: `python generar.py`.

Usa Yu Gothic Bold, que viene con Windows; el programa solo lleva las imágenes, así que no hace falta tenerla.
"""
import math
import random
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

ANCHO, ALTO, ZOOM = 144, 80, 2  # se dibuja pequeño y se amplía sin suavizar, como el resto de la mascota
PALABRAS = {  # palabra, dos colores del relleno y color del estallido
    "emocionante": ("感動！", (255, 244, 150), (255, 150, 20), (214, 16, 34)),
    "lo_mejor": ("最高！", (255, 255, 255), (120, 230, 255), (20, 70, 200)),
    "temazo": ("神曲！", (255, 235, 255), (255, 120, 220), (110, 20, 160)),
    "que_fuego": ("熱い！", (255, 250, 120), (255, 90, 20), (60, 8, 8)),
}


def gruesa(mascara, n):
    for _ in range(n):
        mascara = mascara.filter(ImageFilter.MaxFilter(3))
    return mascara


def cartel(palabra, claro, oscuro, fondo, azar):
    k = 4  # el texto se traza grande y se reduce
    fuente = ImageFont.truetype("YuGothB.ttc", 46 * k)
    texto = Image.new("L", (ANCHO * k, ALTO * k))
    ImageDraw.Draw(texto).text((ANCHO * k / 2 + 10 * k, ALTO * k / 2), palabra, 255, fuente, "mm", stroke_width=1)
    # Inclinado y subiendo hacia la derecha, como un grito
    texto = texto.transform(texto.size, Image.Transform.AFFINE, (1, 0.22, -0.11 * ALTO * k, 0.1, 1, -0.05 * ANCHO * k), Image.Resampling.BICUBIC)
    texto = texto.resize((ANCHO, ALTO), Image.Resampling.BOX).point(lambda v: 255 if v > 118 else 0)

    img = Image.new("RGBA", (ANCHO, ALTO))
    puntas = 22
    for escala, color in ((1.0, (0, 0, 0)), (0.95, (255, 255, 255)), (0.88, fondo)):
        azar.seed(palabra)
        borde = []
        for i in range(puntas * 2):
            a = i * math.pi / puntas
            r = (azar.uniform(0.9, 1.0) if i % 2 == 0 else azar.uniform(0.66, 0.76)) * escala
            borde.append((ANCHO / 2 + math.cos(a) * r * (ANCHO / 2 - 1), ALTO / 2 + math.sin(a) * r * (ALTO / 2 - 1)))
        ImageDraw.Draw(img).polygon(borde, color)
    # Trama de puntos, como la de imprenta
    d = ImageDraw.Draw(img)
    for y in range(0, ALTO, 4):
        for x in range((y // 4 % 2) * 2, ANCHO, 4):
            if img.getpixel((x, y))[:3] == fondo and y > ALTO * 0.5:
                d.point([(x, y), (x + 1, y)], tuple(v * 6 // 10 for v in fondo))
    negro = gruesa(texto, 2)
    img.paste((0, 0, 0, 255), (1, 1), negro)
    img.paste((0, 0, 0, 255), (0, 0), negro)
    relleno = Image.new("RGBA", img.size)
    for y in range(ALTO):
        t = min(max((y / ALTO - 0.25) / 0.5, 0), 1)
        t = round(t * 4) / 4
        ImageDraw.Draw(relleno).line([(0, y), (ANCHO, y)], tuple(int(a + (b - a) * t) for a, b in zip(claro, oscuro)) + (255,))
    img.paste(relleno, (0, 0), texto)
    brillo = ImageChops.subtract(texto, ImageChops.offset(texto, 0, 1))
    img.paste((255, 255, 255, 255), (0, 0), brillo)
    return img.resize((ANCHO * ZOOM, ALTO * ZOOM), Image.Resampling.NEAREST)


for nombre, datos in PALABRAS.items():
    img = cartel(*datos, random.Random())
    img.save(Path(__file__).parent / f"{nombre}.png", optimize=True)
