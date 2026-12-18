# Tek Klavye Kapısı

*Warp Notes'ta not açma, oluşturma ve eylemleri tek klavye refleksine indirme fikri.*

## Problem Statement

**How might we**, günlük kullanan ve klavyeden ayrılmayan bir kullanıcı için, bir düşünceyi açılmış, adlandırılmış ve bağlanmış bir nota dönüştürmeyi daha az adımla mümkün kılmak — onu arama, form ve menü arasında hangisini kullanacağını düşünmeye zorlamadan?

**Hedef kullanıcı:** Warp Notes'u günlük kullanan kişi (sen).
**Başarı:** Aynı işi daha az adımla yapmak; yeni bir kavram öğrenmeden.

## Recommended Direction

**A — Tek klavye kapısı** birincil yön. Quick open (`Ctrl+P`) yalnızca var olanı açmaz; aradığın ad yoksa tek ve açık bir "Create" satırıyla notu oluşturur. Aynı mantığın devamı olarak `Ctrl+Shift+P` küratörlü bir komut paleti açar ve eylemlerin nerede saklı olduğunu bilme zorunluluğunu kaldırır. Komut paleti adım sayısından çok keşfedilebilirliği hedefler; "daha az adım"ın ana kaynağı quick open create ve `[[` tamamlama.

MVP'yi bir adım daha daralttım: **ilk doğrulama dilimi yalnızca quick open'da oluşturma.** Komut paleti aynı yönün hemen sonraki dilimi; ikisini birlikte göndermek iki ayrı varsayımı aynı anda test etmek olur. `[[` tamamlama üçüncü dilim.

Onaylanan ikinci dalga **B — form yerine yazma yüzeyi**: `Ctrl+N` form açmaz, boş not açar; dosya adı başlıkta düzenlenir. B'ye ancak A günlük kullanımda işe yaradıktan sonra geçilir. C (oturum geri yükleme) bu turda yok; mevcut sekme sözleşmesini değiştiren ayrı bir karar.

## Key Assumptions to Validate

- [ ] **"Ara, bulamayınca baştan başla" döngüsü gerçekten acı veriyor.** — Bir hafta boyunca `Ctrl+P` → yok → `Esc` → `Ctrl+N` → adı tekrar yaz sayısını not et. MVP'nin değeri bu sayının düşmesi.
- [ ] **Quick open'dan oluşturma kaza notu üretmez.** — Bir haftalık kullanımda yanlış oluşturulan not sayısı 0'a yakın olmalı. "Create" yalnızca tam eşleşme yokken ve en sonda görünmeli.
- [ ] **Oluşturma satırı var olan notu açmayı yavaşlatmaz.** — Eşleşmeler hep önce; Create son satır.
- [ ] **Komut adları akılda kalır.** — İkinci dilime geçmeden önce beş sık eylemi yalnızca paletten yap; hâlâ menüde arıyorsan adlar/öncelikler yanlış.
- [ ] **`[[` tamamlama kit'te mevcut davranışı bozmaz.** — Üçüncü dilimden önce 1 günlük teknik deneme: Enter/Tab/Esc, IME, undo, live preview.
- [ ] **B gerçekten değerli.** — Son 10 not oluşturmani hatırla: çoğunda başlık/klasör ilk cümleden sonra netleşiyorsa ikinci dalga açılır.

## MVP Scope — İlk Dilim

**İş:** Not açma ile not oluşturmayı aynı kapıya indirmek.

**In**

- `Ctrl+P` içinde var olan notlar önce; tam eşleşme yoksa yalnızca tek bir "Create '<ad>' in <mevcut klasör>" satırı.
- Enter notu oluşturur, açar, imleci gövdeye koyar. Ad sanitize edilir; geçersiz ad/çakışma dosya yazmadan hata verir.
- Klasör bağlamı mevcut formla aynı: açık notun klasörü → ağaç imlecinin klasörü → scope kökü.
- Aynı adlı not varsa onu açar; quick open'dan ikinci kopya oluşturmaz. Klasör veya template seçimi gereken işler mevcut "New note…" formunda kalır.
- Probe'lar: oluşturma/başarı, tam eşleşme/çakışma, geçersiz ad, var olan quick open davranışının gerilememesi.

**Out (bu dilim)**

- Komut paleti — sonraki dilim.
- `[[` tamamlama/oluşturma — sonraki dilim.
- B (form yerine yazma) — ikinci dalga.
- C (oturum geri yükleme) — ayrı sözleşme kararı.
- Quick open'da içerik arama, `folder/name` yazma, aynı adlı ikinci kopya, birleşik `>` paleti.

**Done when**

- Yeni bir not `Ctrl+P` → ad → Enter ile açılıyor; imleç gövdede.
- Var olan notlar aynı akışta açılıyor; tam eşleşme yokken Create satırı doğru klasörü gösteriyor.
- Bir haftalık kullanımda kaza notu yok; yeni notların çoğu quick open'dan oluşturuluyor.
- İlgili probe'lar ve mevcut testler yeşil.

## A'nın Sonraki Dilimleri

**2. Komut paleti.**
`Ctrl+Shift+P`; küratörlü ~12 komut, eylem adı + kısayol, bağlama göre yalnızca geçerli olanlar, Enter ile çalıştırma, Esc ile kapatma. Komutlar mevcut kod yollarını çağırır; ikinci bir uygulama mantığı olmaz. İlk set önerisi: New note…, New from template…, Today's note, Search notes, Toggle list, Switch sort, Outline and links, Duplicate note, Copy as Markdown, Copy as HTML, Settings, Keyboard shortcuts. Kısayol sayfasına "Commands" satırı eklenir. Son kullanılanlar ve görünür bir fare giriş noktası sonraki karar.

**3. `[[` tamamlama.**
`[[` yazınca mevcut notlar fuzzy önerilir; eşleşme yoksa `Create "foo"`. Seçim linki yerleştirir; "oluştur" notu oluşturup linki çözer. "Oluştur ve aç" ayrı satır. Kit'te öneri yüzeyi gerekir; en derin teknik iş.

## İkinci Dalga — B

A'nın MVP'si bir hafta kullanıldıktan sonra:

- `Ctrl+N` boş not açar; "Untitled" seçili gelir; başlık editörün üstünde düzenlenebilir olur; ilk anlamlı içerik gelene kadar dosya yazılmaz.
- Klasör, başlık altında küçük bir breadcrumb; tıklayınca taşınır.
- Mevcut F2/rename + wikilink rewrite kurallarıyla aynı testler; boş "Untitled" temizliği ve save lifecycle.
- Form tamamen kalkmaz; "New note in…" olarak kalır.
- **Geçiş kapısı:** Son 10 notun çoğunda başlık/klasör ilk cümleden sonra netleşiyorsa.

## Not Doing (and Why)

- **Graph, Canvas, plugin API, sync** — Obsidian'ın gücü; bu turun "daha az adım" hedefi değil, büyük yüzeyler.
- **Reading/Source modları, Focus mode** — bu turda seçilmedi; mod sayısını artırıp keşfedilebilirliği zorlaştırabilir.
- **Oturum/sekme geri yükleme** — mevcut "sekmeler kalıcı değildir" sözleşmesini değiştirir; multi-instance bağlamı belirsiz. Ayrı karar.
- **Formun kaldırılması** — B ikinci dalga; MVP'de form klasör/template için kalır.
- **Genel komut kayıt sistemi / plugin API** — palet küratörlü ilk sınıf komutlarla sınırlı; mimariyi büyütmek erken.
- **Quick open'ı içerik aramasına çevirmek** — search ayrı bir iş; tek kapıyı erken boğmamak.
- **"Her buton için komut"** — palet küratörlü kalmalı; aksi halde çöplüğe döner.
- **Otomatik oluşturma** — yalnızca açık "Create" satırı; yazım hatası not üretmesin.

## Open Questions

- "Create" satırı yalnızca tam eşleşme yokken mi görünecek? (Öneri: evet.)
- Aynı adlı not başka klasördeyken ikinci kopya oluşturma gerekli mi? (MVP: hayır.)
- İlk komut seti bu 12 mi? "Focus tags" gibi bir komut girmeli mi?
- Başarı eşiği ne? (Öneri: Bir haftada yeni notların en az yarısı quick open'dan ve 0 kaza notu.)
- Palet için görünür bir fare girişi istiyor musun, yoksa kısayol + kısayol sayfası yeterli mi?
