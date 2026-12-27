"""Dibuja las dos mascotas de ojos de gato: `ojo/` (uno) y `ojos/` (dos y la nariz).

Uso: python generar.py. Cada expresión es una lista de poses; los cuadros intermedios se calculan.
Todas empiezan y acaban en la pose de reposo, para que al encadenarlas no se note el corte.
Los ojos se dibujan en unidades propias: el ojo va más o menos de -1 a 1 en cada eje.
"""
from pathlib import Path

import numpy as np
from PIL import Image

NEGRO = (0, 0, 0)
LAGRIMA = (120, 205, 255)
ROJO = dict(borde=(120, 6, 14), fondo=(226, 20, 28), brasa=(255, 104, 28), sombra=(168, 10, 20))
PALETAS = {
    "verde": dict(borde=(12, 78, 16), fondo=(58, 178, 52), brasa=(150, 236, 96), sombra=(30, 122, 34)),
    "morado": dict(borde=(66, 14, 110), fondo=(160, 44, 226), brasa=(240, 130, 255), sombra=(108, 24, 168)),
    "celeste": dict(borde=(8, 74, 112), fondo=(36, 178, 230), brasa=(170, 250, 255), sombra=(18, 122, 176)),
    "oro": dict(borde=(128, 70, 4), fondo=(250, 176, 24), brasa=(255, 240, 130), sombra=(200, 124, 10)),
    "naranja": dict(borde=(128, 44, 4), fondo=(244, 110, 20), brasa=(255, 200, 80), sombra=(184, 72, 10)),
}

# cierre: 0 abierto, 1 cerrado. redondo: quita el ceño. ceja: baja el párpado por el lado de la nariz.
# sube: altura del párpado de abajo en el centro (1 = sin levantar). arco: su curva. pw/ph: media pupila.
BASE = dict(cierre=0.0, cierre2=0.0, redondo=0.0, ceja=0.0, sube=1.0, arco=0.5, x=0.0, y=0.0, pw=0.15, ph=0.50,
            lagrima=-1.0, agua=0.0, nariz=0.0, tiembla=0.0,
            salto=0.0, barrido=-2.0, fase=0.0)  # salto: baja el ojo entero. barrido: línea del escáner. fase: barras del ecualizador
DIBUJOS = {
    "corazon": ["0110110", "1111111", "1111111", "0111110", "0011100", "0001000"],
    "estrella": ["0001000", "0001000", "1111111", "0111110", "0011100", "0110110", "1100011"],
    "diamante": ["0111110", "1111111", "1111111", "0111110", "0011100", "0001000"],
    "creeper": ["11000011", "11000011", "00011000", "00111100", "00111100", "00100100"],
    "equis": ["1100011", "1110111", "0111110", "0011100", "0111110", "1110111", "1100011"],
    "triangulo": ["0001000", "0011100", "0011100", "0111110", "0111110", "1111111"],
    "cubo": ["1111111", "1001001", "1001001", "1111111", "1000001", "1111111"],
    "rayo": ["0001110", "0011100", "0111110", "0001100", "0011000", "0010000"],
    "copa": ["1111111", "1011101", "1011101", "0111110", "0011100", "0111110"],
    "nota": ["00111111", "00111111", "00100001", "00100001", "00100001", "01100011", "11100111", "11000110"],
    "mira": ["000010000", "001111100", "010010010", "010000010", "110010011", "010000010", "010010010", "001111100", "000010000"],
}


class Lienzo:
    def __init__(self, ancho, alto, zoom, unidad, ojos, nariz, color):
        self.w, self.h, self.zoom, self.u = ancho // zoom, alto // zoom, zoom, unidad / zoom
        self.ojos, self.nariz, self.color = ojos, nariz, color
        self.Y, self.X = np.mgrid[0:self.h, 0:self.w] + 0.5

    def pinta(self, p, forma="rendija"):
        img = np.zeros((self.h, self.w, 3), np.uint8)
        for i, (cx, cy, espejo) in enumerate(self.ojos):
            x = (self.X - cx / self.zoom - round(p["tiembla"])) / self.u
            y = (self.Y - cy / self.zoom) / self.u - p["salto"]
            self.ojo(img, p, -x if espejo else x, y, -p["x"] if espejo else p["x"],
                     p["cierre2"] if i else p["cierre"], forma, espejo)
        if self.nariz:
            nx, ny = self.nariz
            x = np.abs(self.X - nx / self.zoom) / self.u
            y = (self.Y - ny / self.zoom) / self.u - p["nariz"]
            img[(y >= 0.07 - 0.22 * x**2) & (y <= 0.42 - 0.62 * x - 0.13 * x**2) & (x < 0.5)] = self.color["fondo"]
        return img

    def ojo(self, img, p, x, y, mira_x, cierre, forma, espejo):
        """`forma`: la de la pupila y, tras una barra, el color del ojo: "estrella/oro"."""
        forma, _, tono = forma.partition("/")
        r = p["redondo"]
        ex = np.clip(np.abs((x - 0.05) / 1.1), 0, 1) ** 2.3
        abajo = -0.2 + 1.14 * (1 - ex) ** (1 / 2.3)
        arriba = 0.281 * x**2 + 0.638 * x - 0.6
        arriba = arriba * (1 - r) - 1.4 * r + p["ceja"] * (x + 0.3)
        arriba = np.maximum(arriba, -0.2 - 1.14 * (1 - ex) ** (1 / 2.3))
        abajo = np.minimum(abajo, p["sube"] + p["arco"] * x**2)
        # Al cerrarse, el párpado de arriba baja y el de abajo sube un poco
        hueco = np.maximum(abajo - arriba, 0)
        arriba, abajo = arriba + hueco * 0.72 * cierre, abajo - hueco * 0.28 * cierre
        fina = 3.4 / self.u if cierre > 0.95 else 0
        dentro = (np.abs(x - 0.05) < 1.1) & (y > arriba - fina / 2) & (y < abajo + fina / 2) & (hueco > 0.02)
        c = PALETAS.get(tono, self.color)
        img[dentro] = c["borde"]
        ei = (np.abs((x - 0.05) / 0.89)) ** 2.3 + np.abs((y + 0.2) / 0.93) ** 2.3 <= 1
        grueso = 0.1 + 0.1 * min(max((p["sube"] - 0.6) / 0.4, 0), 1)
        iris = dentro & ei & (y > arriba + 0.09) & (y < abajo - grueso * (1 - cierre))
        if cierre > 0.95:
            return
        img[iris] = c["fondo"]
        a, b = x - mira_x, y - p["y"] - 0.02
        trama = (np.floor(self.X) + np.floor(self.Y)) % 2 == 0
        d = np.hypot(a, b * 0.8)
        img[iris & ((d < 0.42) | ((d < 0.55) & trama))] = c["brasa"]
        s = y - arriba
        img[iris & ((s < 0.17) | ((s < 0.24) & trama))] = c["sombra"]
        pw, ph = p["pw"], p["ph"]
        if forma in DIBUJOS:
            m = np.array([[int(v) for v in fila] for fila in DIBUJOS[forma]], bool)
            if espejo and forma == "nota":  # las demás son simétricas o no se nota
                m = m[:, ::-1]
            alto, ancho = m.shape
            e = pw * 7 / 3 / ancho
            f, k = np.floor(b / e + alto / 2).astype(int), np.floor(a / e + ancho / 2).astype(int)
            ok = (f >= 0) & (f < alto) & (k >= 0) & (k < ancho)
            pupila = np.zeros_like(ok)
            pupila[ok] = m[f[ok], k[ok]]
        elif forma == "barras":
            k = np.floor((a + 0.5) / 0.2)
            alta = 0.12 + (pw + 0.1) * np.abs(np.sin(p["fase"] + k * 2.1))
            pupila = (k >= 0) & (k < 5) & ((a + 0.5) % 0.2 < 0.14) & (b < 0.42) & (b > 0.42 - 1.5 * alta)
        elif forma == "bloque":
            pupila = np.maximum(np.abs(a), np.abs(b)) < pw
        else:
            pupila = (np.abs(a) / pw) ** (1 + min(pw / 0.42, 1)) + (b / ph) ** 2 <= 1
        img[iris & pupila] = NEGRO
        img[iris & (np.abs(x - p["barrido"]) < 0.06)] = (255, 250, 220)
        if p["agua"] > 0:
            nivel = np.minimum(abajo, 0.74) - p["agua"]
            img[iris & (y > nivel)] = LAGRIMA
        if p["lagrima"] >= 0:
            ly = 0.75 + p["lagrima"] * 0.75
            gota = np.hypot(x + 0.45, (y - ly) * 0.8) < 0.13
            gota |= (np.abs(x + 0.45) < 0.04) & (y > ly - 0.26) & (y < ly)
            img[gota] = LAGRIMA


def anima(lienzo, poses, ms=80):
    """`poses`: (cambios sobre BASE, tiempo quieta, cuadros hasta la siguiente, [pupila])."""
    cuadros = []
    for i, (cambios, quieta, n, *forma) in enumerate(poses):
        pose, sig = BASE | cambios, BASE | poses[min(i + 1, len(poses) - 1)][0]
        cuadros.append((lienzo.pinta(pose, *forma), quieta))
        for k in range(1, n):
            t = k / n
            t = t * t * (3 - 2 * t)
            cuadros.append((lienzo.pinta({c: pose[c] + (sig[c] - pose[c]) * t for c in BASE}, *forma), ms))
    return cuadros


def guarda(ruta, lienzo, cuadros):
    unidos = []  # los cuadros iguales seguidos se juntan
    for img, ms in cuadros:
        if unidos and np.array_equal(unidos[-1][0], img):
            unidos[-1][1] += ms
        else:
            unidos.append([img, ms])
    colores = np.unique(np.concatenate([c.reshape(-1, 3) for c, _ in unidos]), axis=0)
    paleta = Image.new("P", (1, 1))
    paleta.putpalette(colores.tobytes())
    ims = [Image.fromarray(c).quantize(palette=paleta, dither=Image.Dither.NONE)
           .resize((lienzo.w * lienzo.zoom, lienzo.h * lienzo.zoom), Image.Resampling.NEAREST) for c, _ in unidos]
    ims[0].save(ruta, save_all=True, append_images=ims[1:], duration=[m for _, m in unidos], loop=0, disposal=1, optimize=False)
    total = sum(m for _, m in unidos) / 1000
    print(f"{ruta.parent.name}/{ruta.stem}: {len(ims)} cuadros, {total:.1f} s")
    return total


def expresiones(dos):
    cerrar = dict(cierre=1.0, cierre2=1.0)
    guino = dict(cierre2=1.0) if dos else dict(cierre=1.0)
    ira = dict(ceja=0.2, sube=0.66, arco=-0.15, pw=0.1)
    sorpresa = dict(redondo=1.0, pw=0.09, ph=0.3)
    feliz = dict(redondo=0.55, sube=0.12, y=-0.28, pw=0.24, ph=0.42)
    amor = dict(redondo=0.45, pw=0.34)
    latido = amor | dict(pw=0.46)
    pena = dict(redondo=0.3, ceja=-0.95, pw=0.34, y=0.1)
    piensa = dict(ceja=0.1, y=-0.12)
    foco = dict(ceja=0.08, sube=0.7, arco=-0.15, pw=0.09)
    arrugar = dict(nariz=-0.08)
    fin = ({}, 160, 1)
    return {
        # Casi quieto: un parpadeo, un respiro y otro doble
        "reposo": [({}, 1500, 2), (cerrar, 90, 2), ({}, 1700, 2), (cerrar, 90, 2), ({}, 160, 2), (cerrar, 90, 2), ({}, 700, 1)],
        # Entrecierra despacio, tiembla de rabia, vigila a los lados y se relaja
        "enfadado": [({}, 120, 5), (ira, 350, 1), (ira | dict(tiembla=1), 80, 1), (ira | dict(tiembla=-1), 80, 1),
                     (ira | dict(tiembla=1) | arrugar, 80, 1), (ira | dict(tiembla=-1), 80, 1), (ira, 200, 3),
                     (ira | dict(x=-0.25), 450, 4), (ira | dict(x=0.25), 450, 3), (ira, 250, 5), fin],
        # Sonríe, guiña y vuelve
        "feliz": [({}, 120, 5), (feliz, 350, 2), (feliz | dict(sube=0.0) | arrugar, 220, 2), (feliz, 300, 2),
                  (feliz | guino, 240, 2), (feliz, 600, 5), fin],
        # Se le abre la pupila al buscar con la mirada
        "curioso": [({}, 120, 4), (dict(x=-0.42, pw=0.34), 450, 5), (dict(x=0.42, pw=0.34), 450, 4),
                    (dict(x=0.1, y=0.25, pw=0.4), 350, 3), (dict(pw=0.4) | arrugar, 160, 2), (dict(pw=0.4), 200, 4), fin],
        # Se encoge un instante, se abre de golpe y parpadea para creérselo
        "sorpresa": [({}, 120, 2), (dict(cierre=0.35, cierre2=0.35), 80, 2), (sorpresa | dict(pw=0.06, ph=0.2), 700, 2),
                     (sorpresa, 400, 2), (sorpresa | cerrar, 90, 2), (sorpresa, 500, 5), fin],
        # Cierra los ojos y al abrirlos la pupila es un corazón; se va igual
        "amor": [({}, 200, 3), (cerrar, 120, 3, "corazon"), (amor, 140, 2, "corazon"), (latido, 140, 2, "corazon"),
                 (amor, 120, 2, "corazon"), (latido, 420, 2, "corazon"), (amor, 140, 2, "corazon"), (latido, 140, 2, "corazon"),
                 (amor, 200, 3, "corazon"), (cerrar, 120, 3), fin],
        # Se le caen los párpados, se llena de agua y suelta una lágrima
        "triste": [({}, 120, 5), (pena, 300, 2), (pena | dict(agua=0.08), 200, 3), (pena | dict(agua=0.22), 350, 2),
                   (pena | dict(agua=0.18, lagrima=0), 80, 7), (pena | dict(agua=0.06, lagrima=1), 80, 1),
                   (pena, 350, 3), (cerrar, 160, 3), fin],
        "pensando": [({}, 120, 3), (piensa | dict(x=0.3), 500, 3), (piensa | dict(x=0, y=-0.22), 350, 3),
                     (piensa | dict(x=-0.3), 500, 3), (piensa | dict(x=0, y=-0.22), 350, 3), fin],
        # Se concentra y sigue la partida
        "jugando": [({}, 120, 4), (foco, 200, 2), (foco | dict(x=-0.3), 220, 3), (foco | dict(x=0.25), 220, 2),
                    (foco | dict(x=-0.1), 180, 3), (foco | dict(x=0.4), 260, 3), (foco | dict(pw=0.16), 300, 4), fin],
        # Como «amor», con la pupila cuadrada
        "minecraft": [({}, 200, 3), (cerrar, 120, 3, "bloque"), (dict(pw=0.3), 200, 3, "bloque"), (dict(x=-0.3, pw=0.26), 350, 3, "bloque"),
                      (dict(x=0.25, pw=0.26), 350, 3, "bloque"), (dict(pw=0.34) | arrugar, 350, 3, "bloque"), (cerrar, 120, 3), fin],
    }


def tramos(*partes):
    """Encadena trozos con otra pupila; el cambio ocurre con los ojos cerrados."""
    cerrar = dict(cierre=1.0, cierre2=1.0)
    lista = [({}, 200, 3)]
    for forma, poses in partes:
        lista += [(cerrar, 120, 3, forma)] + [(*p, forma) for p in poses]
    return lista + [(cerrar, 120, 3), ({}, 160, 1)]


def juegos(dos):
    """Repertorio de cada juego: más largo, porque se ve durante toda la partida."""
    cerrar = dict(cierre=1.0, cierre2=1.0)
    ira = dict(ceja=0.2, sube=0.66, arco=-0.15, pw=0.1)
    susto = dict(redondo=1.0, pw=0.09, ph=0.3)
    feliz = dict(redondo=0.55, sube=0.12, y=-0.28, pw=0.24, ph=0.42)
    pena = dict(redondo=0.3, ceja=-0.95, pw=0.34, y=0.1)
    foco = dict(ceja=0.08, sube=0.7, arco=-0.15, pw=0.09)
    normal = "rendija"

    def tiembla(pose, veces, forma=None):
        extra = (forma,) if forma else ()
        return [(pose | dict(tiembla=1 if i % 2 else -1), 80, 1, *extra) for i in range(veces)]

    def late(pose, chica, grande, veces, ms=160):
        return [(pose | dict(pw=grande if i % 2 else chica), ms, 2) for i in range(veces * 2)]

    abierto = dict(redondo=0.35)
    pica = [(dict(x=0.2, y=-0.2, pw=0.26, salto=-0.05), 140, 2), (dict(x=0.02, y=0.26, pw=0.26, salto=0.06), 140, 2)]
    torre = [(dict(x=(-0.2, 0.2)[i % 2], y=0.3 - i * 0.13, pw=0.22), 330, 3) for i in range(6)]
    baile = [(feliz | dict(x=(-0.25, 0.25)[i % 2], salto=(0.07, -0.06)[j]), 90, 2) for i in range(6) for j in (0, 1)]
    nave = [(foco | dict(y=(-0.3, 0.3)[i % 2], salto=(-0.06, 0.06)[i % 2], x=0.2), 100, 5) for i in range(7)]
    brinco = [(abierto | dict(pw=0.32, y=y, salto=s), ms, 3) for _ in range(7)
              for y, s, ms in ((0.05, 0.07, 120), (-0.12, -0.08, 80), (0.05, 0.04, 80))]
    return {
        "minecraft_picar": tramos(("bloque", pica * 5), ("diamante/celeste", late(abierto, 0.3, 0.4, 5))),
        "minecraft_creeper": tramos(("creeper/verde", [(dict(redondo=0.6, pw=0.3), 900, 3), (dict(redondo=0.6, pw=0.3, x=0.2), 700, 3),
                                     (dict(redondo=0.6, pw=0.34), 500, 1), *tiembla(dict(redondo=0.8, pw=0.38), 14)]),
                                    (normal, [(susto, 900, 2), (susto | cerrar, 90, 2), (susto, 500, 3)])),
        "minecraft_enderman": tramos(("rendija/morado", [(dict(pw=0.12), 700, 3), (dict(x=-0.4, pw=0.12), 600, 4), (dict(x=0.4, pw=0.12), 600, 3),
                                      (dict(y=0.25, pw=0.2), 700, 3), (ira, 900, 1), *tiembla(ira | dict(redondo=0.5), 10), (dict(pw=0.12), 500, 3)])),
        "minecraft_noche": [({}, 200, 4), (dict(pw=0.4), 700, 4), (dict(pw=0.42, x=-0.4), 600, 5), (dict(pw=0.42, x=0.4), 600, 2),
                            (susto, 500, 1), *tiembla(susto, 6), (susto | cerrar, 90, 2), (dict(pw=0.4, cierre=0.4, cierre2=0.4, x=0.35), 900, 5),
                            (dict(pw=0.4, cierre=0.4, cierre2=0.4, x=-0.35), 900, 4), (dict(pw=0.3), 400, 4), ({}, 160, 1)],
        "minecraft_construir": tramos(("bloque", torre + [(dict(y=-0.36, pw=0.34), 500, 4)] + torre[:3] + [(feliz | dict(pw=0.3), 900, 3)])),
        "fortnite_apuntar": tramos(("mira", [(dict(x=-0.3, pw=0.42), 450, 4), (dict(x=0.25, y=-0.1, pw=0.42), 450, 4), (dict(x=0.05, pw=0.3), 600, 1),
                                    *tiembla(dict(x=0.05, pw=0.3), 6), (dict(x=-0.2, y=0.1, pw=0.42), 400, 4), (dict(x=-0.1, pw=0.3), 500, 1),
                                    *tiembla(dict(x=-0.1, pw=0.3), 6), (dict(pw=0.42), 500, 3)])),
        "fortnite_baile": [({}, 120, 4), *baile, (feliz | (dict(cierre2=1.0) if dos else dict(cierre=1.0)), 350, 2), *baile[:8], (feliz, 400, 5), ({}, 160, 1)],
        "fortnite_caida": [({}, 200, 3), (susto | dict(y=0.3, pw=0.16), 500, 1), *tiembla(susto | dict(y=0.3, pw=0.16), 12),
                           (susto | dict(x=-0.35, y=0.25, pw=0.16), 400, 4), (susto | dict(x=0.35, y=0.25, pw=0.16), 400, 3),
                           *tiembla(susto | dict(y=0.3, pw=0.16), 8), (dict(cierre=0.7, cierre2=0.7, salto=0.08), 200, 3), (foco, 700, 4), ({}, 160, 1)],
        "fortnite_victoria": tramos(("estrella/oro", late(abierto, 0.32, 0.42, 7) + [(feliz | dict(y=-0.2, pw=0.36), 900, 3)] + late(abierto, 0.32, 0.42, 3))),
        "fortnite_tormenta": tramos(("rayo/morado", [(dict(x=0.35, pw=0.32), 600, 4), (dict(x=-0.35, pw=0.32), 600, 3), (dict(pw=0.36), 200, 1),
                                     *tiembla(dict(pw=0.4), 8), (dict(x=0.35, pw=0.32), 500, 4), *late(abierto, 0.3, 0.42, 5, 120), (dict(pw=0.32), 400, 3)])),
        "geometry_saltar": tramos(("cubo/verde", brinco)),
        "geometry_nave": [({}, 200, 4), *nave, (foco | dict(x=0.2), 300, 4), ({}, 160, 1)],
        "geometry_choque": tramos(("cubo/celeste", brinco[:6]), ("equis", [(abierto | dict(pw=0.4), 200, 1), *tiembla(abierto | dict(pw=0.4), 8),
                                   (abierto | dict(pw=0.36), 700, 3)]), (normal, [(pena, 900, 3), (ira, 900, 3)])),
        "geometry_ritmo": tramos(("triangulo/celeste", late(abierto, 0.24, 0.42, 6, 130)), ("triangulo/morado", late(abierto, 0.24, 0.42, 6, 130))),
        "geometry_completado": tramos(("cubo/oro", brinco[:9]), ("estrella/oro", late(abierto, 0.32, 0.42, 6))),
        "arc_escaneo": tramos(("rendija/naranja", [(dict(barrido=-1.3, pw=0.12), 300, 14), (dict(barrido=1.3, pw=0.12), 300, 14), (dict(barrido=-1.3, pw=0.12), 200, 3),
                               (foco | dict(barrido=-1.3, x=0.3), 700, 3), (foco | dict(barrido=-1.3), 200, 10), (dict(barrido=1.3, pw=0.12), 300, 1), (dict(pw=0.12), 300, 3)])),
        "arc_sigilo": [({}, 200, 4), *[(dict(cierre=0.5, cierre2=0.5, x=x, pw=0.2), ms, 5) for x, ms in ((-0.4, 900), (0.4, 900), (0.0, 500), (0.4, 700), (-0.4, 900))],
                       (susto, 700, 3), (dict(cierre=0.6, cierre2=0.6, pw=0.2), 800, 4), ({}, 160, 1)],
        "arc_alerta": tramos((normal, [(ira, 300, 1), *tiembla(ira, 8)]), ("rendija/naranja", [(susto, 500, 1), *tiembla(susto, 8), (susto | dict(x=0.3), 400, 3), (susto | dict(x=-0.3), 400, 3)]),
                             (normal, [(ira, 900, 3)])),
        "arc_apuntar": tramos(("mira/naranja", [(dict(x=0.3, pw=0.42), 600, 5), (dict(x=-0.25, pw=0.42), 600, 5), (dict(pw=0.28), 900, 1), *tiembla(dict(pw=0.28), 4),
                               (dict(x=0.2, y=-0.12, pw=0.42), 500, 4), (dict(x=0.1, pw=0.28), 800, 1), *tiembla(dict(x=0.1, pw=0.28), 4), (dict(pw=0.42), 400, 3)])),
        "arc_botin": tramos((normal, [(dict(y=0.28, x=-0.25, pw=0.3), 600, 4), (dict(y=0.28, x=0.25, pw=0.3), 600, 3)]),
                            ("diamante/oro", late(abierto, 0.3, 0.42, 5) + [(feliz | dict(y=-0.2, pw=0.34), 900, 3)])),
        "jugando_concentrado": [({}, 200, 4), *[(foco | dict(x=x, y=y), ms, 3) for x, y, ms in ((-0.3, 0, 500), (0.35, 0.05, 400), (0.1, -0.1, 700), (-0.35, 0.1, 400), (0.0, 0.0, 900),
                                (0.3, -0.1, 400), (-0.1, 0.05, 600), (0.4, 0.0, 500))], (foco | cerrar, 90, 2), (foco, 900, 5), ({}, 160, 1)],
        "jugando_victoria": tramos(("copa/oro", late(abierto, 0.3, 0.4, 6)), (normal, [(feliz, 900, 3), (feliz | dict(sube=0.0), 300, 2), (feliz, 700, 3)])),
        "jugando_derrota": tramos(("equis", [(abierto | dict(pw=0.36), 900, 2), *tiembla(abierto | dict(pw=0.36), 4)]),
                                  (normal, [(pena, 900, 3), (pena | dict(agua=0.18), 700, 3), (pena, 500, 3), (ira, 900, 3)])),
        "jugando_tension": [({}, 200, 4), (foco, 700, 1), *tiembla(foco, 4), (foco | dict(x=0.3), 500, 3), (susto, 600, 2), (susto | cerrar, 90, 2), (susto, 300, 3),
                            (foco | dict(x=-0.3), 700, 3), (foco, 400, 1), *tiembla(foco, 6), (dict(cierre=0.3, cierre2=0.3, pw=0.1), 900, 4), ({}, 160, 1)],
    }


def compas(lienzo, golpes):
    """Un baile a 120 golpes por minuto: el programa lo acelera o lo frena para que cada golpe caiga con la canción.

    `golpes`: (pose en el golpe, pose entre dos golpes, [pupila]). Cada uno dura 500 ms."""
    fuerza, tiempo = (1.0, 0.8, 0.42, 0.12, 0.0, 0.45), (80, 80, 90, 80, 80, 90)
    mezcla = lambda a, b, t: {c: b[c] + (a[c] - b[c]) * t for c in BASE}
    cuadros = []
    for i, (golpe, suelto, *forma) in enumerate(golpes):
        ultimo = i + 1 == len(golpes)
        golpe, suelto = BASE | (golpe if i else {}), BASE | suelto
        sig, *_, forma_sig = (*golpes[(i + 1) % len(golpes)], *(() if len(golpes[(i + 1) % len(golpes)]) > 2 else ("rendija",)))
        for k, (f, ms) in enumerate(zip(fuerza, tiempo)):
            if k < 5:
                pose, dibujo = mezcla(golpe, suelto, f), (forma or ["rendija"])[0]
            else:
                pose, dibujo = mezcla(BASE | sig, suelto, f), forma_sig
            if ultimo and k > 2:
                pose, dibujo = mezcla(BASE, pose, (k - 2) / 3), "rendija"
            cuadros.append((lienzo.pinta(pose, dibujo), ms))
    return cuadros


def musica(dos):
    """Expresiones para cuando suena música: 16 golpes cada una."""
    cerrar = dict(cierre=1.0, cierre2=1.0)
    feliz = dict(redondo=0.55, sube=0.12, y=-0.28, pw=0.24, ph=0.42)
    abierto = dict(redondo=0.35)
    ira = dict(ceja=0.2, sube=0.66, arco=-0.15, pw=0.1)
    entornado = dict(redondo=0.4, cierre=0.5, cierre2=0.5, pw=0.3, y=0.1)
    lado = lambda i: 1 if i % 2 else -1

    def dibujo(pose, chica, grande, formas):
        """Entra y sale con los ojos cerrados y cambia de color a la mitad."""
        lista = [({}, cerrar)]
        for n, forma in enumerate(formas):
            veces = 15 // len(formas) if n + 1 < len(formas) else 15 - 15 // len(formas) * n
            for i in range(veces):
                golpe = abierto | pose(i) | dict(pw=grande)
                lista.append((golpe, cerrar if i + 1 == veces else abierto | pose(i) | dict(pw=chica), forma))
        return lista

    guinos = (dict(cierre=1.0), dict(cierre2=1.0)) if dos else (cerrar, {})
    return {
        # Cabecea con los ojos sonrientes
        "musica_ritmo": [(feliz | dict(salto=0.13, nariz=0.08, x=0.18 * lado(i // 4)), feliz | dict(salto=-0.07, x=0.18 * lado(i // 4))) for i in range(16)],
        # Notas en las pupilas
        "musica_notas": dibujo(lambda i: dict(salto=0.05 * lado(i)), 0.34, 0.5, ["nota/celeste", "nota/morado", "nota/oro"]),
        # Se deja llevar con los ojos entornados
        "musica_vaiven": [(entornado | dict(tiembla=9 * lado(i), salto=0.1, cierre=0.75, cierre2=0.75), entornado | dict(tiembla=5 * lado(i))) for i in range(16)],
        # Un ecualizador en cada ojo
        "musica_ecualizador": dibujo(lambda i: dict(fase=i * 1.3), 0.02, 0.5, ["barras/verde", "barras/celeste"]),
        # Sacude la cabeza como en un concierto
        "musica_rock": [(ira | dict(salto=0.24, nariz=0.2, tiembla=lado(i)), ira | dict(salto=-0.14, nariz=-0.1)) for i in range(16)],
        # El corazón le late con la canción
        "musica_corazon": dibujo(lambda i: {}, 0.3, 0.46, ["corazon"]),
        # Guiña un ojo y luego el otro
        "musica_baile": [(feliz | guinos[i % 2] | dict(salto=0.08, tiembla=4 * lado(i), nariz=-0.08), feliz | dict(salto=-0.05)) for i in range(16)],
        # Se le llenan los ojos de estrellas
        "musica_emocion": dibujo(lambda i: dict(redondo=0.7), 0.32, 0.48, ["estrella/oro", "estrella/naranja"]),
    }


def main():
    raiz = Path(__file__).parent
    lienzos = {
        "ojo": Lienzo(240, 210, 3, 90, [(116, 122, False)], None, ROJO),
        "ojos": Lienzo(320, 180, 2, 49, [(59, 65, False), (261, 65, True)], (160, 150), ROJO),
    }
    for nombre, lienzo in lienzos.items():
        (raiz / nombre).mkdir(exist_ok=True)
        quieto = lienzo.pinta(BASE)
        dos = lienzo.nariz is not None
        largas = juegos(dos)
        for expresion, poses in (expresiones(dos) | largas).items():
            cuadros = anima(lienzo, poses)
            assert all(np.array_equal(cuadros[i][0], quieto) for i in (0, -1)), f"{expresion} no enlaza con el reposo"
            falta = 3000 - sum(ms for _, ms in cuadros)
            if falta > 0:  # el último cuadro ya es el reposo: que espere ahí
                cuadros[-1] = (cuadros[-1][0], cuadros[-1][1] + falta)
            total = guarda(raiz / nombre / f"{expresion}.gif", lienzo, cuadros)
            menos, mas = (4, 13) if expresion in largas else (3, 5)
            assert menos <= total <= mas, f"{expresion} debe durar entre {menos} y {mas} segundos"
        for expresion, golpes in musica(dos).items():
            cuadros = compas(lienzo, golpes)
            assert all(np.array_equal(cuadros[i][0], quieto) for i in (0, -1)), f"{expresion} no enlaza con el reposo"
            total = guarda(raiz / nombre / f"{expresion}.gif", lienzo, cuadros)
            assert total == 8, f"{expresion} no va a compás"


main()
