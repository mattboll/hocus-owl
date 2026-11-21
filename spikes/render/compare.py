#!/usr/bin/env python3
"""Builds docs/spikes/04-bakeoff/: the screenshots, trimmed to their content
and saved as WebP, and index.html, one row per mail, the three views side by
side in each theme, with a score field per engine and mail (kept in the
viewer's browser, and copyable as text for the report).
"""
import json, pathlib, html, sys
from PIL import Image, ImageChops

HERE = pathlib.Path(__file__).resolve().parent
SHOTS = HERE / 'out' / 'shots'
DEST = HERE.parents[1] / 'docs' / 'spikes' / '04-bakeoff'
VIEWS = [('blitz', 'Blitz'), ('webkit', 'WebKitGTK 6'), ('read', 'Vue de lecture')]
MAX_H = 2400

NOTES = {
    '01-person-reply': "Une réponse d'une personne, façon Gmail : citation, signature.",
    '02-cerberus-fluid': 'Cerberus « fluid » (MIT) : newsletter fluide, une colonne.',
    '03-cerberus-hybrid': 'Cerberus « hybrid » (MIT) : colonnes qui se replient, images.',
    '04-cerberus-responsive': 'Cerberus « responsive » (MIT) : media queries.',
    '05-leemunroe': 'Mail transactionnel simple (Lee Munroe, MIT).',
    '06-postmark-receipt': 'Postmark (MIT) : reçu avec tableau de lignes.',
    '07-postmark-invoice': 'Postmark (MIT) : facture.',
    '08-postmark-password-reset': 'Postmark (MIT) : réinitialisation de mot de passe.',
    '09-postmark-comment': 'Postmark (MIT) : notification de commentaire.',
    '10-postmark-invitation': 'Postmark (MIT) : invitation.',
    '11-postmark-trial': "Postmark (MIT) : fin d'essai.",
    '12-postmark-welcome': 'Postmark (MIT) : bienvenue, plusieurs blocs.',
    '13-postmark-dunning': 'Postmark (MIT) : relance de paiement.',
    '14-outlook-mso': 'Écrit par nous : balisage Outlook (MSO, VML, tableau Word).',
    '15-dark-logo': 'Écrit par nous : logo transparent au texte noir (mode sombre).',
    '16-color-scheme': 'Écrit par nous : déclare ses propres styles sombres.',
    '17-wide-and-long': 'Écrit par nous : tableau de 700 px, URL de 300 caractères.',
    '18-phishing': "Écrit par nous : hameçonnage (bandeau fixe, texte caché, formulaire).",
    '19-newsletter-fr': 'Écrit par nous : lettre de club, listes, colonnes, citation.',
    '20-remote-vectors': "Écrit par nous : toutes les façons de charger à distance (CONT-06), nettoyées.",
    '21-big-newsletter': 'Cerberus « hybrid » répété neuf fois : une newsletter de 300 Ko (essai 5, temps du premier rendu).',
}


def trim(im, bg):
    """Cuts the background rows under the content."""
    rgb = im.convert('RGB')
    diff = ImageChops.difference(rgb, Image.new('RGB', rgb.size, bg))
    box = diff.getbbox()
    h = min(rgb.height, MAX_H, (box[3] + 16) if box else 64)
    return rgb.crop((0, 0, rgb.width, max(64, h)))


def main():
    DEST.mkdir(parents=True, exist_ok=True)
    (DEST / 'img').mkdir(exist_ok=True)
    slugs = sorted({p.name.split('.')[0] for p in SHOTS.glob('*.png')})
    rows = []
    for slug in slugs:
        cells = {}
        for theme, bg in (('light', (0xf4, 0xf5, 0xf8)), ('dark', (0x16, 0x1a, 0x26))):
            for view, _ in VIEWS:
                src = SHOTS / f'{slug}.{view}.{theme}.png'
                if not src.exists():
                    continue
                vbg = (255, 255, 255) if (view == 'read' and theme == 'light') else bg
                im = trim(Image.open(src), vbg)
                name = f'{slug}.{view}.{theme}.webp'
                im.save(DEST / 'img' / name, 'WEBP', quality=82)
                cells[(view, theme)] = (name, im.height)
        rows.append((slug, cells))

    def fig(cells, view, theme):
        if (view, theme) not in cells:
            return '<div class="miss">—</div>'
        name, h = cells[(view, theme)]
        return f'<img loading="lazy" src="img/{name}" width="656" height="{h}" alt="{view} {theme}">'

    body = []
    for slug, cells in rows:
        note = NOTES.get(slug, 'Un de tes mails (dossier privé, jamais commité).')
        cols = ''.join(
            f'<div class="col"><div class="eh"><b>{label}</b>'
            f'<label>Note <select data-k="{slug}:{view}"><option value="">—</option>'
            + ''.join(f'<option>{n}</option>' for n in range(0, 6)) +
            f'</select></label></div>'
            f'<div class="pair"><div class="th l">{fig(cells, view, "light")}</div>'
            f'<div class="th d">{fig(cells, view, "dark")}</div></div></div>'
            for view, label in VIEWS)
        body.append(f'<section id="m-{slug}"><h2>{html.escape(slug)}</h2><p>{html.escape(note)}</p><div class="cols">{cols}</div></section>')

    page = PAGE.replace('{{ROWS}}', '\n'.join(body)).replace('{{COUNT}}', str(len(rows)))
    (DEST / 'index.html').write_text(page, encoding='utf-8')
    print(len(rows), 'mails →', DEST)


PAGE = """<title>Comparaison des rendus</title>
<meta name="claude:viewport-fit-sides" content="cover">
<style>
:root{--bg:#f3f4f8;--surface:#fff;--ink:#151a28;--dim:#5b6276;--rim:#dde1ea;--acc:#3b5bdb}
@media (prefers-color-scheme: dark){:root:not([data-theme="light"]){--bg:#0f121b;--surface:#171b27;--ink:#e8eaf2;--dim:#a2a8bb;--rim:#2a3043;--acc:#8fb3ff;color-scheme:dark}}
:root[data-theme="dark"]{--bg:#0f121b;--surface:#171b27;--ink:#e8eaf2;--dim:#a2a8bb;--rim:#2a3043;--acc:#8fb3ff;color-scheme:dark}
*{box-sizing:border-box}
body{background:var(--bg);color:var(--ink);font:14px/1.5 system-ui,-apple-system,"Segoe UI",sans-serif;margin:0}
.wrap{padding-block:24px 60px;padding-left:max(16px,env(safe-area-inset-left,0px));padding-right:max(16px,env(safe-area-inset-right,0px));display:flex;flex-direction:column;gap:28px}
header{display:flex;flex-direction:column;gap:8px;max-width:900px}
h1{margin:0;font-size:26px}
h2{margin:0;font:600 15px ui-monospace,monospace}
section{background:var(--surface);border:1px solid var(--rim);border-radius:12px;padding:14px;display:flex;flex-direction:column;gap:8px;min-width:0}
section>p{margin:0;color:var(--dim)}
.cols{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:12px;overflow-x:auto}
.col{min-width:0;display:flex;flex-direction:column;gap:6px}
.eh{display:flex;justify-content:space-between;align-items:center;gap:8px}
.pair{display:grid;grid-template-columns:1fr 1fr;gap:6px}
.th{max-height:520px;overflow:auto;border:1px solid var(--rim);border-radius:8px;background:#fff}
.th.d{background:#161a26}
.th img{display:block;width:100%;height:auto}
.miss{padding:20px;color:var(--dim)}
select{font:inherit}
.bar{display:flex;gap:10px;align-items:center;flex-wrap:wrap}
button{font:inherit;padding:6px 12px;border-radius:8px;border:1px solid var(--rim);background:var(--surface);color:var(--ink);cursor:pointer}
textarea{width:100%;min-height:90px;font:12px ui-monospace,monospace;background:var(--surface);color:var(--ink);border:1px solid var(--rim);border-radius:8px}
@media (max-width:900px){.cols{grid-template-columns:minmax(0,1fr)}}
</style>
<div class="wrap">
<header>
<h1>Comparaison des rendus HTML</h1>
<p>{{COUNT}} mails, chacun après le même nettoyage (contenu distant coupé : les images distantes sont des cases grises à leur taille). Trois rendus : <b>Blitz</b>, <b>WebKitGTK 6</b>, et notre <b>vue de lecture</b> (le mail réduit à du texte structuré). Pour chacun, à gauche le thème clair, à droite le sombre. Les vignettes défilent.</p>
<p>Note chaque rendu de 0 (illisible) à 5 (comme prévu). Tes notes restent dans ce navigateur ; « Copier les notes » les met en texte pour me les donner.</p>
<div class="bar"><button type="button" id="copy">Copier les notes</button><span id="st"></span></div>
<textarea id="out" readonly hidden></textarea>
</header>
{{ROWS}}
</div>
<script>
const K='hocus-owl-bakeoff';
let s={};try{s=JSON.parse(localStorage.getItem(K)||'{}')}catch(e){}
document.querySelectorAll('select[data-k]').forEach(el=>{if(s[el.dataset.k])el.value=s[el.dataset.k];el.addEventListener('change',()=>{s[el.dataset.k]=el.value;try{localStorage.setItem(K,JSON.stringify(s))}catch(e){}});});
document.getElementById('copy').addEventListener('click',()=>{
 const lines=[...document.querySelectorAll('select[data-k]')].map(el=>el.dataset.k+' '+(el.value||'-'));
 const t=lines.join('\\n');const o=document.getElementById('out');o.value=t;o.hidden=false;o.select();
 navigator.clipboard&&navigator.clipboard.writeText(t).then(()=>{document.getElementById('st').textContent='Copié.'},()=>{document.getElementById('st').textContent='Sélectionné : Ctrl+C.'});
});
</script>
"""

if __name__ == '__main__':
    sys.exit(main())
