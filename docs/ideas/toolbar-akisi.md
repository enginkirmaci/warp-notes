# Toolbar Akışı

*Warp Notes'ta biçimlendirmeyi tıklama ritüelinden çıkarıp yazmanın parçası yapma fikri.*

## Problem Statement

**How might we**, not yazarken biçimlendirmeyi "önce metni seç, sonra butona tıkla" ritüelinden çıkarıp, tıkladığı anda imleci notun içinde bırakan, boş satırda bile başlatan ve yazmaya devam ettiren bir akışa dönüştürmek?

**Hedef kullanıcı:** Warp Notes'un her kullanıcısı. İlk kez açan kişi ne yapabileceğini toolbar'a bakarak anlamalı; günlük kullanan klavyeden ayrılmamalı.

**Başarı:** Boş satırda H1/liste/task tıklandığında önek oraya gelir ve yazmaya devam edilir; toolbar ile kısayol aynı komutta aynı sonucu verir; imlecin bulunduğu blok toolbar'da görünür; task listesi tıklama/Enter/Tab ile akar; yeni biçimler toolbar'ı büyütmeden eklenir.

## Recommended Direction

**Tek yön: toolbar, editörün ikinci motoru değil, görünür kabuğu.**

1. **Tek motor + odak.** Toolbar butonları kendi string işlemlerini değil, editörün kısayollarla kullandığı eylemleri çağırır ve her tıklamada odağı editöre geri verir. Boş satır hatası bu düzeltmeyle kaybolur; undo, seçim ve IME davranışı kısayolla aynı olur.
2. **Durum ve akış.** Toolbar imlecin bulunduğu bloktan etkin biçimi okur (başlık seviyesi, liste türü, task, alıntı, kod bloğu); butonlar basılı görünür, hover'da isim ve kısayol çıkar. Listeyi sürdürme, girintileme ve task checkbox'ı zaten çalışıyor; eksik olan toolbar'dan aynı yola girmek.
3. **Tek "Ekle" kapısı.** Yeni biçimler için toolbar'a bir "Ekle" menüsü: Tablo ve Callout (canlı önizlemede zaten destekleniyor). Tablo, mevcut satır/sütun şeritleriyle düzenlenir.

Sıra önemli: 1 olmadan 2 yanlış durum gösterir; 2 olmadan 3 keşfedilemez bir buton yığını olur. İlk dilim yeni bir editör motoru değil; toolbar'ı mevcut motora bağlamak, durumunu göstermek ve tek bir Ekle kapısı açmak. Kit paylaşıldığı için yeni davranış ya opt-in kalmalı ya da tüm uygulamalarda tutarlı olmalı.

## Key Assumptions to Validate

- [ ] **Toolbar tıklaması odağı editörden alıyor.** — Probe: editör odaklıyken H1'e tıkla, hemen yaz; metne eklenmeli.
- [ ] **Tek motor geçişi klavye davranışını bozmuyor.** — Kit testleri + probe: Ctrl+B/I/K/L, Enter ile devam, Tab ile girinti.
- [ ] **Etkin durum kullanıcı için değerli.** — 5 kişiye "şu an başlıkta mısın, paragrafta mısın?" diye sor; toolbar'a bakarak cevaplayabiliyorlar mı?
- [ ] **"Ekle" menüsü keşfedilebilir.** — Yeni bir notta tablo/callout'u 10 saniyede bulabiliyor mu?
- [ ] **Kit değişikliği diğer uygulamaları bozmuyor.** — warp-agent, warp-flow, warp-pomodoro, warp-station testleri; yeni davranış ya opt-in ya her yerde tutarlı.

## MVP Scope

**In**

- Toolbar'daki 14 komut editör eylemlerine bağlanır; tıklama odağı editöre geri verir.
- Boş satırda H1/H2/H3, bullet, numbered, task ve quote çalışır; dolu paragrafta H1 satırı dönüştürür ve ikinci basış geri alır.
- Etkin biçim göstergesi ve hover ipucu (isim + mevcut kısayol: Ctrl+B/I/K/L). Bu dilimde yeni kısayol tanımlanmaz.
- Etkin durum (editör revision'ı + seçim aralığı) anahtarlı önbellekle hesaplanır; her frame parse yok.
- Task listesi toolbar'dan başlatılabilir; imleç tamamlanmış bir task satırındayken de buton "Task" (basılı) görünür. Checkbox tıklama, Enter ile yeni kutu ve Tab ile girinti aynı yoldan tutarlı çalışır.
- "Ekle" menüsü: Tablo (2 sütun × 2 satır + başlık; imleç ilk başlık hücresinde) ve Callout (`> [!note]`).
- Probe'lar: boş satır, odak, etkin durum, task akışı, Ekle menüsü ve mevcut klavye testlerinin gerilememesi.

**Out (bu dilim)**

- Yüzen seçim toolbar'ı ve toolbar'ı tamamen kaldırma.
- `/` slash menüsü, highlight, dipnot.
- Task için tarih, filtre, sayaç, öncelik.
- Tablo/callout düzenleme motorunu yeniden yazmak — var olanı kullanmak.
- Toolbar'ı özelleştirme, son kullanılanlar.

**Done when:** Boş satırda H1/liste/task tıklanıp hemen yazılabiliyor; toolbar ile kısayol aynı sonucu veriyor; imlecin bloğu toolbar'da görünüyor; task akışı kesintisiz; Tablo/Callout "Ekle"den geliyor; ilgili testler yeşil.

## Kapatılan Kararlar

- **Tablo varsayılanı:** 2 sütun × 2 satır + başlık; imleç ilk başlık hücresinde.
- **Callout tonu:** `note`; kullanıcı `[!tip]` gibi bir başlıkla değiştirebilir.
- **Kısayollar:** Yalnızca mevcut kısayollar gösterilir (Ctrl+B/I/K/L); yeni kısayol eklenmedi.
- **Task göstergesi:** Task satırında buton "Task" (basılı); tamamlanma durumu notun içindeki kutuda kalır.
- **Dolu satırda H1:** Satır dönüştürülür; ikinci basış geri alır.
- **Dipnot atlama:** Referans tıklaması tanıma, tanım etiketi tıklaması son tıklanan referansa götürür; ayrı geri düğmesi yok.
- **Tablo içi dipnot:** Tablo hücresindeki referanslar numaralandırmaya sayılır; Ekle→Footnote kod bloğu ve frontmatter içinde etkisizdir.
- **Slash kabulü:** Insert komutlarında tek Undo token'ı seçili değil, imleci token sonrasında bırakarak geri getirir; token içinde imleç hareketi sorguyu günceller, seçimi başa alır ve kabul tüm yazılmış token'ı siler.

## İkinci Dilim — `/` Menüsü, Highlight, Dipnot

İlk dilimde sonraya bırakılan üç kapı bu dilimde açıldı.

- **Slash menüsü.** Yalnızca satır başında (sütun 0) `/` yazınca açılır; kod bloğu, frontmatter ve tablo satırlarında sıradan metindir. Yazılan `/sorgu` kabul edilene kadar notta kalır. Menü 18 komut sunar (H1–H3, listeler, alıntı, kod bloğu, ayraç, tablo, callout, dipnot, highlight ve satır içi biçimler). `↑↓` gezinir, `Enter`/`Tab` kabul eder, `Esc` o token'ı susturur; satıra tıklamak da kabul eder. Kabul, token'ı silip komutu tek geri alma adımında uygular; insert komutlarında Undo token'ı imleç sonrasında geri getirir. Token içinde imleç hareketi sorguyu imlecin solundaki önekle günceller, seçimi başa alır ve kabul tüm yazılmış token'ı siler. Editör odağı taşınmaz ve scrim yoktur. `[[` bağlantı tamamlayıcısı ile aynı anda açılmaz.
- **Highlight.** `Format::Highlight`, `==metin==` sarmasını mevcut satır içi biçim yoluyla uygular; parser ve çizim zaten destekliyordu. Slash ve Ekle menülerinde yer alır; toolbar'a yeni buton eklenmedi.
- **Dipnot.** Seçim `[^N]` ile değiştirilir; N, belgedeki mevcut referans ve tanımların (tablo hücreleri dahil) en küçük boş pozitif tam sayısıdır. Belge sonuna `[^N]: ` tanımı boş satırla ayrılarak eklenir; imleç gövdede referansın hemen ardında kalır. Tek geri alma adımıdır. Referansa tıklamak eşleşen tanıma, tanım etiketine tıklamak son tıklanan referansa götürür. Ekle→Footnote kod bloğu/frontmatter içinde etkisiz kalır (slash menüsü zaten orada açılmaz).
- **Ekle menüsü.** Tablo ve Callout'un yanına Highlight ve Footnote satırları eklendi.

Bu dilimde bilinçli olarak yok: highlight için ayrı toolbar butonu ve yeni kısayol seti.

## Not Doing (and Why)

- **Yüzen seçim toolbar'ı** — "her kullanıcı" keşfedilebilirlik hedefiyle çalışır; kalıcı toolbar'ın alternatifi, eki değil.
- **Toolbar'ı tamamen silmek** — aynı sebep; ayrıca mevcut görsel dil ve yeni kullanıcı beklentisi.
- **Task metadata (tarih, öncelik, filtre)** — akış oturmadan kapsamı büyütür.
- **İkinci motoru koruyup iki yeri ayrı düzeltmek** — teknik borcu büyütür; asıl hata kaynağı bu ikilik.

## Open Questions

Bu turdaki açık sorular yukarıdaki kararlarla kapandı; şimdilik açık soru yok.
