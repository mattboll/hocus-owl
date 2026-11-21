#!/usr/bin/env python3
"""Builds the bake-off corpus: raw mails (as a sender wrote them) and their
inline parts, numbered in the order the comparison page shows them.

Output: build/NN-slug.html and, when a mail has inline parts,
build/NN-slug.parts/<content-id> (the bytes a cid: URL resolves to).
The maintainer's own mails go in ../private/*.html (git-ignored) and are
picked up as P1, P2, ...
"""
import re, sys, zlib, struct, pathlib, shutil

HERE = pathlib.Path(__file__).resolve().parent
OUT = HERE / 'build'

POSTMARK_VALUES = {
    'name': 'Alex', 'product_name': 'Kanbo', 'product_url': 'https://kanbo.example',
    'company_name': 'Kanbo SAS', 'company_address': '12 rue des Lilas, 69003 Lyon',
    'action_url': 'https://kanbo.example/action', 'login_url': 'https://kanbo.example/login',
    'username': 'alex.martin', 'support_url': 'https://kanbo.example/aide', 'support_email': 'aide@kanbo.example',
    'help_url': 'https://kanbo.example/aide', 'live_chat_url': 'https://kanbo.example/chat',
    'sender_name': 'L\'équipe Kanbo', 'trial_length': '14 jours', 'trial_start_date': '1er novembre 2026',
    'trial_end_date': '28 novembre 2026', 'trial_extension_url': 'https://kanbo.example/prolonger',
    'feedback_url': 'https://kanbo.example/avis', 'export_url': 'https://kanbo.example/export',
    'operating_system': 'Linux', 'browser_name': 'Firefox',
    'invite_sender_name': 'Claire Dumas', 'invite_sender_organization_name': 'Ondine',
    'commenter_name': 'Thomas Vidal', 'body': 'Je propose de passer la limite à 600 requêtes par minute.',
    'timestamp': '26 nov. 2026, 8:12', 'action_text': 'Voir le commentaire',
    'receipt_id': 'R-2026-11-0042', 'date': '26 novembre 2026', 'purchase_date': '26 novembre 2026',
    'total': '148,20 €', 'amount': '148,20 €', 'description': 'Abonnement équipe, novembre',
    'credit_card_brand': 'Visa', 'credit_card_last_four': '4417', 'billing_url': 'https://kanbo.example/factures',
    'expiration_date': '12/28', 'invoice_id': 'F-2026-118', 'due_date': '5 décembre 2026',
    'invoice_details': '', 'receipt_details': '',
}
EACH_ROWS = [
    {'description': 'Abonnement équipe (5 membres), novembre', 'amount': '120,00 €'},
    {'description': 'Stockage supplémentaire, 50 Go', 'amount': '28,20 €'},
]


def fill_postmark(html):
    def each(m):
        block = m.group(2)
        return ''.join(re.sub(r'{{\s*(\w+)\s*}}', lambda k: row.get(k.group(1), POSTMARK_VALUES.get(k.group(1), '…')), block) for row in EACH_ROWS)
    html = re.sub(r'{{#each (\w+)}}(.*?){{/each}}', each, html, flags=re.S)
    html = re.sub(r'{{#\w+[^}]*}}|{{/\w+}}|{{\^\w+}}', '', html)
    return re.sub(r'{{{?\s*(\w+)\s*}?}}', lambda k: POSTMARK_VALUES.get(k.group(1), '…'), html)


def png(w, h, pixel):
    """A PNG of w×h from pixel(x, y) -> (r, g, b, a)."""
    raw = b''.join(b'\0' + b''.join(bytes(pixel(x, y)) for x in range(w)) for y in range(h))
    chunk = lambda t, d: struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 6, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw, 9)) + chunk(b'IEND', b'')


def dark_logo():
    # A transparent logo with black marks: invisible on a naively darkened mail.
    def px(x, y):
        bar = 8 <= y < 32 and (x % 28) < 18 and x < 150
        return (0, 0, 0, 255) if bar else (0, 0, 0, 0)
    return png(160, 40, px)


MAILS = [
    ('01-person-reply', 'ours/01-person-reply.html'),
    ('02-cerberus-fluid', 'third_party/cerberus/cerberus-fluid.html'),
    ('03-cerberus-hybrid', 'third_party/cerberus/cerberus-hybrid.html'),
    ('04-cerberus-responsive', 'third_party/cerberus/cerberus-responsive.html'),
    ('05-leemunroe', 'third_party/leemunroe/email-inlined.html'),
    ('06-postmark-receipt', 'third_party/postmark/receipt.html'),
    ('07-postmark-invoice', 'third_party/postmark/invoice.html'),
    ('08-postmark-password-reset', 'third_party/postmark/password-reset.html'),
    ('09-postmark-comment', 'third_party/postmark/comment-notification.html'),
    ('10-postmark-invitation', 'third_party/postmark/user-invitation.html'),
    ('11-postmark-trial', 'third_party/postmark/trial-expiring.html'),
    ('12-postmark-welcome', 'third_party/postmark/welcome.html'),
    ('13-postmark-dunning', 'third_party/postmark/dunning.html'),
    ('14-outlook-mso', 'ours/14-outlook-mso.html'),
    ('15-dark-logo', 'ours/15-dark-logo.html'),
    ('16-color-scheme', 'ours/16-color-scheme.html'),
    ('17-wide-and-long', 'ours/17-wide-and-long.html'),
    ('18-phishing', 'ours/18-phishing.html'),
    ('19-newsletter-fr', 'ours/19-newsletter-fr.html'),
    ('20-remote-vectors', 'ours/20-remote-vectors.html'),
]


def main():
    if OUT.exists():
        shutil.rmtree(OUT)
    OUT.mkdir()
    for slug, src in MAILS:
        html = (HERE / src).read_text(encoding='utf-8')
        if 'postmark' in src:
            html = fill_postmark(html)
        (OUT / f'{slug}.html').write_text(html, encoding='utf-8')
    # A heavy newsletter (about 300 KB) for spike 5's time to first pixel:
    # Cerberus "hybrid" with its body repeated.
    hybrid = (HERE / 'third_party/cerberus/cerberus-hybrid.html').read_text(encoding='utf-8')
    head, _, rest = hybrid.partition('<body')
    body = '<body' + rest.split('</body>')[0]
    inner = body[body.index('>') + 1:]
    big = head + '<body>' + ''.join(inner.replace('Praesent laoreet', f'Section {i}: praesent laoreet') for i in range(1, 10)) + '</body></html>'
    (OUT / '21-big-newsletter.html').write_text(big, encoding='utf-8')
    parts = OUT / '15-dark-logo.parts'
    parts.mkdir()
    (parts / 'logo@nimbus').write_bytes(dark_logo())
    for i, f in enumerate(sorted((HERE.parent / 'private').glob('*.html')), 1):
        shutil.copy(f, OUT / f'P{i}-{f.stem}.html')
    print(len(list(OUT.glob('*.html'))), 'mails in', OUT)


if __name__ == '__main__':
    sys.exit(main())
