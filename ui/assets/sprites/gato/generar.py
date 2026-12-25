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

# cierre: 0 abierto, 1 cerrado. redondo: quita el ceño. ceja: baja el párpado por el lado de la nariz.
# sube: altura del párpado de abajo en el centro (1 = sin levantar). arco: su curva. pw/ph: media pupila.
BASE = dict(cierre=0.0, cierre2=0.0, redondo=0.0, ceja=0.0, sube=1.0, arco=0.5, x=0.0, y=0.0, pw=0.15, ph=0.50,
            lagrima=-1.0, agua=0.0, nariz=0.0, tiembla=0.0)
CORAZON = ["0110110", "1111111", "1111111", "0111110", "0011100", "0001000"]


class Lienzo:
    def __init__(self, ancho, alto, zoom, unidad, ojos, nariz, color):
        self.w, self.h, self.zoom, self.u = ancho // zoom, alto // zoom, zoom, unidad / zoom
        self.ojos, self.nariz, self.color = ojos, nariz, color
        self.Y, self.X = np.mgrid[0:self.h, 0:self.w] + 0.5

    def pinta(self, p, forma="rendija"):
        img = np.zeros((self.h, self.w, 3), np.uint8)
        for i, (cx, cy, espejo) in enumerate(self.ojos):
            x = (self.X - cx / self.zoom - round(p["tiembla"])) / self.u
            y = (self.Y - cy / self.zoom) / self.u
            self.ojo(img, p, -x if espejo else x, y, -p["x"] if espejo else p["x"],
                     p["cierre2"] if i else p["cierre"], forma)
        if self.nariz:
            nx, ny = self.nariz
            x = np.abs(self.X - nx / self.zoom) / self.u
            y = (self.Y - ny / self.zoom) / self.u - p["nariz"]
            img[(y >= 0.07 - 0.22 * x**2) & (y <= 0.42 - 0.62 * x - 0.13 * x**2) & (x < 0.5)] = self.color["fondo"]
        return img

    def ojo(self, img, p, x, y, mira_x, cierre, forma):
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
        c = self.color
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
        if forma == "corazon":
            e = pw / 3
            f, k = np.floor(b / e + 3).astype(int), np.floor(a / e + 3.5).astype(int)
            m = np.array([[int(v) for v in fila] for fila in CORAZON], bool)
            ok = (f >= 0) & (f < 6) & (k >= 0) & (k < 7)
            pupila = np.zeros_like(ok)
            pupila[ok] = m[f[ok], k[ok]]
        elif forma == "bloque":
            pupila = np.maximum(np.abs(a), np.abs(b)) < pw
        else:
            pupila = (np.abs(a) / pw) ** (1 + min(pw / 0.42, 1)) + (b / ph) ** 2 <= 1
        img[iris & pupila] = NEGRO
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


def main():
    raiz = Path(__file__).parent
    lienzos = {
        "ojo": Lienzo(240, 210, 3, 90, [(116, 122, False)], None, ROJO),
        "ojos": Lienzo(320, 180, 2, 49, [(59, 65, False), (261, 65, True)], (160, 150), ROJO),
    }
    for nombre, lienzo in lienzos.items():
        (raiz / nombre).mkdir(exist_ok=True)
        quieto = lienzo.pinta(BASE)
        for expresion, poses in expresiones(lienzo.nariz is not None).items():
            cuadros = anima(lienzo, poses)
            assert all(np.array_equal(cuadros[i][0], quieto) for i in (0, -1)), f"{expresion} no enlaza con el reposo"
            falta = 3000 - sum(ms for _, ms in cuadros)
            if falta > 0:  # el último cuadro ya es el reposo: que espere ahí
                cuadros[-1] = (cuadros[-1][0], cuadros[-1][1] + falta)
            total = guarda(raiz / nombre / f"{expresion}.gif", lienzo, cuadros)
            assert 3 <= total <= 5, f"{expresion} debe durar entre 3 y 5 segundos"


main()
