# Sorular ve verdiğim kararlar

Sen yokken önerimle ilerledim. Karar gerektiren her nokta burada: seçenekler, tercihim, şu an ne yaptığım ve fikrini değiştirirsen neyin değişeceği.

**Kısa yol:** aşağıdaki ilk dört tabloda her sorunun yanında önerim yazıyor. "Öneriler tamam" demen yeterli; farklı düşündüklerinin numarasını yaz. Ayrıntısı aynı numarayla aşağıda.

## Önce bunlara bak

### 1. Canlıya çıkmadan önce şart

| No | Soru | Önerim |
|---|---|---|
| S1 | Kod GitHub'da: `rewrite` dalı, PR #1. Kontroller çalışmadı, hesapta ödeme ya da harcama sınırı sorunu var | Billing & plans sayfasına bakılsın, sonra kontroller yeniden başlatılsın |
| S14 | Tedarikçi servisi nasıl olsun? O olmadan burada arama ve rezervasyon yapılamaz | Bugünkü Go kütüphanesinin önüne ince bir servis |
| S3 | Canlıdaki `own_portal` yedeği | Günlük otomatik yedek ve bir kez geri yükleme denemesi. Yedeği siz alırsınız |
| S51 | Program nerede derlensin? | GitHub'da. Sunucu hazır imajı indirsin |
| S37 | Acente işlerini Go'da tek başına kapatan bir ayar yok | Go'ya küçük bir ayar eklensin, geçiş günü orada kapatılıp burada açılsın |
| S54 | Partner anahtarları ayardan veritabanına ne zaman taşınsın? Go'daki dal henüz birleşmedi | Yedekten sonra, Go tarafında. Burası ondan sonra açılsın |
| S47 | Ölçümleri (bellek, hız, hata) kim toplasın? | Sunucuya Prometheus ve Grafana kurulsun |

### 2. Bugün canlıda olan hatalar

Bunlar Go'da ya da tedarikçi kütüphanesinde. O projelere dokunmuyorum; "düzeltilsin" dersen oradaki oturuma iletirim. Rust'ta doğru yazıldılar (S52 dışında).

Burada yalnız önemlileri var. Go'da bulduğum 111 davranışın tamamı, koddaki yerleriyle birlikte [`GO-FINDINGS.md`](GO-FINDINGS.md) dosyasında duruyor. booking-engine oturumuna 26 Aralık'ta dosyanın yerini ve "Kürşad karar vermeden bir şey değişmesin" notunu ilettim.

| No | Hata | Önerim |
|---|---|---|
| S38 | **Güvenlik:** giriş sayfası, girişten sonra başka bir siteye götürebiliyor | Hemen düzeltilsin, iki dosyada üçer satır |
| S32 | Stripe tahsilatı "alınamadı" diye kaydediliyor | Acelesi yok: canlıda kart ödemesi kapalı ve seçilen sağlayıcı Checkout.com. Stripe açılacaksa önce düzeltilsin, tek satır |
| S52 | Kart ödemesi açılınca, API müşterisiyle limiti ortak olan acente limitini aşabiliyor | Kart açılmadan önce iki sistemde aynı gün düzeltilsin |
| S15 | Bir yerin ilk aramaları "otel yok" diyebiliyor | Düzeltilsin, küçük bir değişiklik |
| S30 | Onay bekleyen değişiklikler birbirini tıkayabiliyor | Düzeltilsin, tek satır |
| S23 | Rezervasyonda odanın pansiyonu kayboluyor | Müşterinin onayladığı pansiyon korunsun |
| S22 | gRPC cevabı tedarikçinin kendi fiyat kodunu gösteriyor | Gizlensin |
| S19 | gRPC'de arama, müşterinin adını verdiği oturumu sürdürmüyor | Düzeltilsin, tek satır |
| S26 | İptalin üç küçük hatası | Üçü de düzeltilsin |
| S4, S5, S6, S7, S12 | Tedarikçi kütüphanesinde beş davranış (iptal, isim, fiyat, ceza tarihi) | Beşi de orada düzeltilsin |

### 3. Senin seçimin

Bu konularda iki sistem de bugün aynı davranıyor. Değişirse müşterinin ya da ekibin gördüğü bir şey değişir, bu yüzden sormadan yapmadım.

| No | Soru | Önerim |
|---|---|---|
| S25 | Portalda yalnızca izleme yetkisi olan kullanıcı rezervasyon iptal edebiliyor | Yalnız görebilsin |
| S29 | Otele yazılan mesaj otele gitmiyor | Gerçekten iletilsin; o güne kadar otomatik cevap bunu söylesin |
| S24 | Partnere giden otel bildirimlerinin çoğu doğrulanmamış bilgi | Yalnız doğrulanmış bilgi kalsın |
| S27 | Değişiklik sürerken aynı rezervasyonun tamamı iptal edilebiliyor | "Değişiklik bitince deneyin" densin |
| S40, S41 | Operatör başka kurumun rezervasyonunu ve oturum günlüğünü görebiliyor | Yalnız kendi kurumunu görsün, ikinci kurum açılmadan önce |
| S42 | Başka kuruma taşınan geliştiricinin eski anahtarı çalışmaya devam ediyor | Anahtarları iptal edilsin |
| S16 | Geniş isim ve şehir aramalarında hangi otellerin geleceği rastgele | Sabit bir sıraya bağlansın. Ölçtüm, en kötü durumda aramaya 16 ms ekliyor |
| S17 | Tek bir otelin bozuk fotoğraf kaydı bütün aramayı düşürebiliyor | O otel fotoğrafsız sayılsın |
| S48 | Oteller için fotoğraf, bina ve harita bilgisi canlıda toplansın mı? | Önce yalnız onay bekleyen çiftler için |
| S53 | Partnerlere hız sınırı konsun mu, dakikada kaç istek? | Hazır, kapalı duruyor. Geçişten sonra gerçek sayılara bakıp konsun |

### 4. Önerimle ilerledim, itirazın yoksa bir şey yapman gerekmez

| No | Konu | Ne yaptım |
|---|---|---|
| S21 | Belleği yöneten ayırıcı | Uzun denemenin sonucu: jemalloc. Büyümeyen tek seçenek oydu |
| S9 | Portal ve acente ekranları | Go'daki dosyaların aynısı sunuluyor |
| S45 | Portal ile partner API | Bugünkü gibi aynı adreste |
| S20 | Görseller | Artık burası da sunuyor, Go'daki gibi kapalı duruyor |
| S31 | Kullanıcının gerçek adresi | Cloudflare'den güvenle okunuyor, hiçbir ayar gerekmiyor |
| S28, S35 | E-postaların kalıcı kuyruğu | Acente sitesi geçerken iki tablo eklenecek; o gün onayını isteyeceğim |
| S33 | Cevabı gelmeyen kart tahsilatı | Go'daki gibi, kendiliğinden yeniden denenmiyor |
| S34 | Değişiklikte otel geç onaylarsa | Go'daki gibi, eski rezervasyon iptal ediliyor |
| S36 | Destek asistanı | Bugünkü servise, aynı metinlerle soruyor |
| S39 | Kaydedilen tedarikçi giriş bilgisi | Burada saklanıyor, denemesi tedarikçi servisine kalıyor |
| S43 | Onaylanan çiftin bir oteli bu arada başka otele katılmışsa | Birleştirilmiyor, operatöre nedeni söyleniyor |
| S44 | Otel eşleme işi | Go'daki yeni kararın gibi: içerik gelince, senkronu yapan başlatıyor |
| S49 | Otel listesi eşleştirirken yapay zekâ | Komut yapay zekâya bağlanmıyor, soruyu ve cevabı dosyayla alıyor |
| S50 | Eşlemenin doğruluğunu ölçen araç | Şimdilik Go'da |
| S46 | Laravel'in hazır React altyapısı | Projede duruyor, yeni ekranlar için |
| S10 | Arama teklifleri | Bellekte, sonra Postgres |
| S18 | Saklanan aramada otel içeriği | Yalnız teklif gelen odalarınki |
| S8 | Hatalı istekte dönen açıklama | Hata kodu aynı, yalnız metni farklı |
| S11 | Repo dili | Kod İngilizce, bu belgeler Türkçe |

### 5. Canlı hakkında bilmediklerim

Canlıya bağlanmıyorum. Çoğunu booking-engine oturumuna sordum, o da bilmiyor. Hiçbiri yazımı durdurmadı; bir müşteri geçmeden önce cevapları gerekli.

| Bilgi | Neden gerekli |
|---|---|
| Sunucunun işlemcisi x86 mı, ARM mı? | İmaj ikisinde de çalışıyor. ARM ise Go'nun bugünkü eşleme puanlarının son haneleri bizimkilerden farklıdır |
| Üretim veritabanına PgBouncer üzerinden mi, doğrudan mı bağlanılıyor? | Rust ikisiyle de çalışıyor, ama ayarı farklı. Belgeler PgBouncer diyor, 22 Ağustos raporu doğrudan bağlantı görmüş |
| Üretim veritabanının saat dilimi UTC mi? (`SHOW timezone`) | Go sunucununkini kullanıyor, framework her bağlantıda UTC yapıyor. UTC değilse listelerdeki "şu günden beri" süzgeci birkaç saat farklı keser |
| Partnerler gerçek rezervasyon gönderiyor mu, acente sitesinde gerçek acente var mı? | Hangi müşteriyle başlanacağını ve geçişin ne kadar dikkat istediğini belirler |
| `IMAGE_CDN_MODE` ne? | Kapalı değilse aynı değer burada da yazılmalı, yoksa bir partnerin sayfasında görseller açılmaz (S20) |
| Fotoğraf, yer ve bina işleri hiç çalıştı mı? | Çalıştıysa S48'deki bilgi zaten var |
| `/api/v1/expedia/` altındaki eski adresleri kullanan partner kaldı mı? | Burada da çalışıyorlar; kimse kullanmıyorsa ileride kaldırılabilir |
| gRPC ile rezervasyon okuyan müşteri `rate_plan_id` alanına bakıyor mu? | Bu alan burada boş dönüyor (S22) |
| Yalnız izleme yetkisi olan biri rezervasyon iptal ediyor ya da değiştiriyor mu? | S25 uygulanırsa artık yapamaz |

---

## Senden cevap bekleyenler

### S14. Tedarikçi servisi nasıl olsun?

24 Aralık'taki kararın: entegrasyonlar burada yapılmaz, ayrı kütüphanede kalır, orası büyük ihtimalle bir servise dönüşür. Bu proje yalnızca booking-engine'in kendisidir (eski S13, kapandı). Bu soru o servisin biçimiyle ilgili. Motorun kendisi yazıldı; canlıda arama ve rezervasyon yapabilmesi için eksik olan büyük parça artık bu servis.

- **A (tercihim):** Bugünkü Go kütüphanesinin önüne ince bir servis konur. Entegrasyonları yeniden yazmak gerekmez, kodları değişmediği için sertifika riski en düşük yol budur. Tedarikçi şifreleri ve ham istek/cevap kayıtları da o serviste kalabilir.
- B: Servis Rust ile yeniden yazılır. Kenara koyduğum kod burada işe yarar, ama tedarikçiler yeniden sertifika isteyebilir.
- C: Servis kurulmaz, motor kütüphaneyi doğrudan kullanır. Kütüphane Go olduğu için bu ancak kütüphane Rust ile yazılırsa olur.

Dikkat edilecek nokta: araya ağ girince rezervasyon isteği servise ulaşıp cevabı yolda kaybolabilir. Servis bu durumda aynı rezervasyonu ikinci kez yapmamalı ve motora "sonuç belirsiz" diyebilmeli. Otel içeriğinin tedarikçiden çekilmesi (Faz 7) de tedarikçiye bağlandığı için, onun yeri de bu kararla belli olur. Portaldaki "içeriği şimdi çek" ve "coğrafyayı şimdi çek" düğmelerinin adresleri bu yüzden burada henüz yok.

Bir nokta daha: bugün motor, tedarikçiye giden ve gelen ham mesajları oturum günlüğüne yazıyor. Şifreler ve bağlantı servise geçerse bu mesajları motor artık görmez. Ya servis kendi günlüğünü tutar ya da mesajları motora geri verir. Tercihim, servisin tutması ve motorun günlüğüne yalnızca numarasını yazması.

Servisin bilmesi gereken bir şey daha var: bir rezervasyonun bizdeki anahtarı tedarikçide hangi adla görünüyor. Bazı tedarikçiler anahtarı kısaltıyor. Cevabı hiç gelmeyen bir rezervasyonu operasyon ekibi tedarikçide bu adla arıyor (`lookup_key`). Servis bu adla kendisi de arayabilirse, sunucu tam rezervasyon sırasında kapandığında sonucu program öğrenir. O anda elimizde tedarikçinin numarası yoktur, bu yüzden bugün hem Go'da hem burada bunu bir kişi elle yapıyor. Tercihim servisin bunu desteklemesi.

Son olarak, bir tedarikçiye aynı anda en çok kaç istek gideceğini de servis tutmalı. Bugün bu sınır her arama için ayrı ayrı var; çok arama aynı anda gelirse tedarikçiye giden istek sayısının üst sınırı yok. Tedarikçiye başka projeler de sorduğu için toplamı yalnız servis bilebilir. Cevap vermeyen bir tedarikçiyi bir süreliğine devre dışı bırakmak da onun işi. Motor böyle bir tedarikçiyi sınırlı süre bekler; acente sitesinde ve canlı akışta ötekilerin sonuçları o sırada zaten görünür.

**Bellek açısından (28 Aralık 2026):** Go'nun canlıdaki ölçümünde, 18 aramada ayrılan belleğin yaklaşık üçte ikisi tedarikçi cevaplarını okurken, çözerken ve günlüğe yazarken harcanıyor: 2.848 MB'ın 1.811 MB'ı. Bu, işlem sırasında ayrılıp bırakılan toplam bellek; servisin sürekli tuttuğu bellek değil. A seçilirse bu iş Go'da kalır, yalnız başka bir servise taşınır; Rust'ın kazancı motorun sürekli tuttuğu tarafta olur. Yine de tercihim A: kütüphane bu işi 24 Aralık'tan beri zaten yarıya yakın azalttı, sertifika riski de en düşük olan yol bu. Servis kurulunca belleği tek başına ölçülmeli; yetmezse en pahalı tedarikçi olan Juniper Rust'a taşınabilir.

Servis hangi dilde olursa olsun, Go'daki bu çalışmadan kalan kurallar: cevap bildirilen boyutu kadar yer ayrılarak okunur, bir kez açılır ve bir kez taranır. Şifre gizleme yalnız ucuz bir ön arama gerek görürse çalışır ve sonucu eski hâliyle bayt bayt karşılaştırılır.

**Şu an:** Motor tedarikçiyi tek bir arayüzün (`crates/supplier`) arkasında görüyor. Geliştirmeyi ve bütün denemeleri sahte tedarikçilerle yaptım. Karardan önce yazdığım HyperGuest, iOL, Juniper ve Expedia kodunu silmedim, `storage/parked/suppliers` klasörüne aldım. Orası projeyle birlikte derlenmiyor ve git'e girmeyecek. İlk üçü kayıtlı cevaplarda Go ile sıfır fark vermişti, Expedia incelenmedi. İstemezsen söyle, silerim.
**Cevabın:**

### S1. Kod nerede saklansın?

Soru sorulduğunda klasör bir git deposu değildi ve kodun tek kopyası bu bilgisayardaydı.

- **A (tercihim):** Klasörü git deposu yapayım, işi anlamlı parçalar hâlinde bir dala commit edeyim, özel GitHub reposuna push edip PR açayım. Repo şu an boş; PR açılabilsin diye önce `main`e yalnız `README.md` ve `.gitignore` dosyalarını koyan küçük bir ilk commit gerekiyor. Main'e birleştirmek sende kalır.
- B: Yalnızca yerelde commit edeyim, push'u sen yap.
- C: Şimdilik böyle kalsın.

Push'tan sonra GitHub'daki kontroller kendiliğinden çalışır ve hesabın derleme dakikalarını kullanır. Onları burada, gönderilecek dosyaların aynısıyla ve Linux'ta önceden çalıştırdım: hepsi geçiyor, iki işlemciyle yaklaşık yarım saat sürüyor. Gönderilecek dosyalarda şifre, `.env`, yedek ya da gerçek müşteri bilgisi yok.

**Şu an:** A yapıldı. Kod `rewrite` dalında, PR #1 olarak duruyor. GitHub kontrolleri başlatmadı: hesapta ödeme ya da harcama sınırı sorunu olduğunu söylüyor (Billing & plans). O düzelince kontroller yeniden başlatılmalı.
**Cevabın:** A (27 Aralık 2026)

### S54. Partnerlerin yeni giriş yöntemi ve anahtarların taşınması

Go'ya 28 Aralık'ta yeni bir giriş yöntemi yazıldı (`feat/partner-oauth-token` dalı, henüz birleşmedi). Partner, anahtarı ve gizli anahtarıyla bir saatlik bir erişim anahtarı alıyor ve isteklerini onunla gönderiyor. Eski imza yöntemi de çalışmaya devam ediyor. Aynı dal, partner anahtarlarını ayardan (`API_CLIENTS`) veritabanına taşıyor; operatör onları portaldan yönetiyor. İkisi de burada var; dala 29 Aralık'ta gelen düzeltmeler de (kapatılan anahtarın, veritabanı o an okunamasa bile hemen geçersiz olması gibi).

Karar isteyen iki nokta:

**1. Taşıma sırası**

- **A (tercihim):** Önce `own_portal` yedeği (S3). Sonra Go'daki dal birleşir ve anahtarlar Go tarafında bir kez aktarılır. Bu sistem canlıya ondan sonra bağlanır.
- B: Anahtarları buradaki komut aktarır (`partner-keys:import`). Sonuç aynı, ama tabloya sütunları yine Go'nun eklemesi gerekir.

Yedek önce gelmeli: ayar silindikten sonra partnerlerin gizli anahtarlarının tek kopyası veritabanında kalıyor. Kaybolursa her partnere yeni anahtar vermek gerekir.

**2. Bir sistemin verdiği erişim anahtarını öteki kabul etsin mi?**

- **A (tercihim):** Evet. Partner bir sistemden ötekine geçerken elindeki erişim anahtarı çalışmaya devam eder.
- B: Hayır. Geçiş anında partner "geçersiz" cevabı alır ve yeni bir tane ister. Programı bunu kendiliğinden yapmıyorsa istekleri durur.

**Şu an:** İkisinde de A. İki sunucuda `SUPPLIER_CREDENTIALS_KEY` ve `PARTNER_TOKEN_SIGNING_KEY` aynıysa kabul edilir. Birinde farklı bir imza anahtarı yazmak B'yi seçmek demektir.
**Cevabın:**

### S3. Canlıdaki `own_portal` şemasının yedeği

İkinci bir sistem canlıya yazmaya başlamadan önce geri yüklenerek denenmiş bir yedek şart. Bu projeden canlıya bağlanılmadığı için yedeği senin (ya da sunucuya erişen birinin) alması gerekiyor.

- **A (tercihim):** Günlük otomatik yedek ve bir kez geri yükleme denemesi. Bu, Rust'tan bağımsız olarak bugün de gerekli.
- B: Yalnızca geçişten hemen önce bir kez almak.

**Şu an:** Kod tarafında bunu bekleyen bir şey yok. Canlıya çıkmadan önce şart.
**Cevabın:**

---

## Go kütüphanesinde bulduğum davranışlar

Bunların hepsi tedarikçi kütüphanesinde, yani bugün canlıda da böyle. Entegrasyonlar orada kaldığı için düzeltme de orada yapılmalı. Ben o repoya dokunmuyorum; hangisinin düzeltileceğine sen karar verirsin.

### S4. HyperGuest iptale "tamam" deyip okunamayan bir cevap gönderirse

Bugün iptal "reddedildi" sayılıyor. Oysa otel iptal etmiş olabilir. O zaman biz rezervasyonu açık sanırız.

- **A (tercihim):** "Belirsiz" sayılsın ve rezervasyon tedarikçiden okunarak netleştirilsin. Diğer üç tedarikçide zaten böyle.
- B: Böyle kalsın.

Kütüphane ve booking-engine oturumlarına sordum: bilinçli bir tercih değil, gözden kaçmış görünüyor. "Okunamayan cevap belirsizdir" kuralı v0.8.0'da yalnızca rezervasyona eklenmiş. booking tarafında bunu yakalayan başka bir kontrol yok. Cevap tamamen **boş** gelirse de benzer bir durum var: hata yok, ama "iptal edilmedi" deniyor.

**Cevabın:**

### S5. iOL'de misafir adından düşen harfler

iOL yalnızca Latin harfleri kabul ediyor. Tanınmayan harfler (ą, ő, ű gibi) sessizce siliniyor: "Kovács Győző" otele "Kovacs Gyz" diye gidiyor.

- **A (tercihim):** Bu harfler sade karşılığına çevrilsin (ő → o). Otelde isim uyuşmazlığını önler.
- B: Tanınmayan harf varsa rezervasyon baştan reddedilsin.
- C: Böyle kalsın.

Kütüphane oturumu: iOL'nin sade harfe çevirmeyi yasaklayan bir kuralı bilinmiyor; tablo zaten bu çeviri için yazılmış, yalnızca eksik. Eksik kalanlar Lehçe, Macarca, Romence, Letonca, İzlandaca gibi dillerin harfleri. Bütün harfler düşerse rezervasyon reddediliyor, bir kısmı düşerse sessizce gidiyor.

**Cevabın:**

### S6. Juniper aramasında tek bozuk fiyat bütün sonucu düşürüyor

Bir oda fiyatı sayı yerine "sonsuz" gibi bir değerle gelirse o aramadaki bütün oteller kayboluyor.

- **A (tercihim):** Yalnızca o fiyat atlansın, günlüğe yazılsın. Kod, hiç okunamayan fiyatı zaten böyle atlıyor.
- B: Böyle kalsın.

Juniper'in böyle bir değer gönderdiği bugüne kadar görülmedi.

**Cevabın:**

### S7. Juniper'de tarihi bozuk iptal kuralı

Yılı 1 olarak gelen bir kural, daha erken biten ücretsiz iptal tarihini unutturuyor. Müşteriye olduğundan geç bir tarih gösterilebilir.

- **A (tercihim):** Tarihi anlamsız kural "hemen cezalı" sayılsın; yanılırsak müşterinin lehine değil, güvenli tarafa yanılırız.
- B: O kural yok sayılsın.
- C: Böyle kalsın.

**Cevabın:**

### S12. Juniper ceza tarihleri sunucunun saat dilimine göre değişebiliyor

Go, Juniper'in yazdığı saat farkı sunucunun kendi saat dilimiyle çakışırsa sunucununkini kullanıyor. Sunucu Avrupa saatinde çalışırsa kış tarihleri bir saat kayıyor. UTC ya da Riyad saatinde sorun yok.

- **A (tercihim):** Kütüphane her zaman Juniper'in yazdığı farkı kullansın.
- B: Böyle kalsın. Sunucular UTC'de çalıştığı sürece sorun görülmez; canlı sunucunun saat dilimini bilmiyorum.

**Cevabın:**

---

## Go servisinde bulduğum davranışlar

### S15. Bir destinasyonun ilk aramaları "otel yok" diyebiliyor

Go bir destinasyonun sınırını ilk aramada parçalara bölüp saklıyor. Aynı anda iki arama gelirse biri yarım durumu görüp boş sonuç dönebiliyor. Yerel kopyada kurduğum yapay bir destinasyonda 600 eşzamanlı aramanın 14'ünde oldu. Yalnızca sınır ilk kez bölünürken ya da değiştirildikten hemen sonra görülebilir.

- **A (tercihim):** Go'da da şimdi düzeltilsin, küçük bir değişiklik: oteller ve parçalar tek sorguda okunmalı.
- B: Rust'a geçişi beklesin.

**Şu an:** Rust tarafı doğru yazıldı ve testi var. booking-engine oturumuna ilettim (`GO-FINDINGS.md`, G6).
**Cevabın:**

### S16. Geniş isim ve şehir filtrelerinde hangi otellerin geleceği rastgele

Filtre üst sınırdan fazla otel bulursa hangilerinin alınacağını veritabanı seçiyor ve bu seçim aramadan aramaya değişebiliyor.

- A: Bugünkü gibi kalsın.
- **B (tercihim):** Seçim sabit bir sıraya bağlansın. Aynı arama hep aynı otelleri verir. 53.719 tedarikçi otelinin durduğu kopyada ölçtüm: "suites" 3 ms yerine 19 ms sürüyor, daha seyrek ve daha yaygın adlarda fark 2 ms'nin altında.

**Şu an:** A, Go ile aynı. Testler iki sistemin aynı otelleri getirdiğini karşılaştırıyor; B'ye geçince Go'dan alınan kayıtların bir kısmını yenilemem gerekir. Go'da da yapılırsa iki sistem hep aynı otelleri gösterir.
**Cevabın:**

### S17. Tek bir otelin bozuk fotoğraf kaydı bütün aramayı düşürebiliyor

Bir otelin fotoğraf alanı liste değilse o aramanın fotoğraf okuması tümden hata veriyor. Elimizdeki kopyada böyle bir kayıt yok.

- A: Bugünkü gibi kalsın.
- **B (tercihim):** O otel "fotoğrafsız" sayılsın, arama devam etsin.

**Şu an:** A, Go ile aynı.
**Cevabın:**

### S19. gRPC'de arama, müşterinin adını verdiği oturumu sürdürmüyor

Müşteri aramasında `x-abeds-session` ile önceki oturumunu söyleyebiliyor. REST'te bu çalışıyor. gRPC'de Go yeni oturumun numarasını başlığa bakmadan önce ürettiği için arama, değişiklik, iptal ve mesaj çağrıları her seferinde yeni oturum açıyor; günlüğe de "bilinmeyen oturum" notu düşüyor. Teklif ve rezervasyon çağrıları etkilenmiyor. Cevaplar doğru, yalnızca günlükte aynı müşterinin adımları dağınık görünüyor.

- **A (tercihim):** Go'da da düzeltilsin, bir satırlık değişiklik.
- B: Rust'a geçişi beklesin.

**Şu an:** Rust, REST'teki gibi oturumu sürdürüyor. booking-engine oturumuna ilettim.
**Cevabın:**

### S22. gRPC rezervasyon cevabı tedarikçinin kendi fiyat kodunu gösteriyor

Partnerden tedarikçiyi gizliyoruz: REST cevabında tedarikçinin fiyat kodu (`rate_plan_id`) ve adı yok. gRPC'de rezervasyon oluşturma cevabı bu kodu olduğu gibi gönderiyor. Koddan tedarikçinin kim olduğu anlaşılabilir.

- **A (tercihim):** Go'da da gizlensin, küçük bir değişiklik.
- B: Rust'a geçişi beklesin.

**Şu an:** Rust iki yolda da gizliyor. Bugünkü tek API müşterisi bu alanı gRPC'den okuyorsa geçişten önce bilmemiz gerekir. booking-engine oturumuna sordum, bilmiyor.
**Cevabın:**

### S23. Rezervasyonda odanın pansiyonu kayboluyor

Tedarikçi fiyatı son kez teyit ederken odanın pansiyonunu (kahvaltı dahil gibi) tekrar etmezse Go, rezervasyonun oda kayıtlarında pansiyonu boş bırakıyor. Doğru bilgi yalnızca rezervasyon satırında kalıyor; partner cevabında oda pansiyonsuz görünüyor.

- **A (tercihim):** Müşterinin onayladığı tekliften gelen pansiyon korunsun, Go'da da.
- B: Go'da kalsın, Rust'a geçişi beklesin.

**Şu an:** Rust koruyor.
**Cevabın:**

### S24. Otel bildirimleri doğrulanmamış bilgi veriyor

Partner bir rezervasyonun "bildirimlerini" istediğinde Go her otel için aynı cümleleri dönüyor: "Giriş 15:00'te açılır", "Otopark <misafir> için ayrıldı". Bunlar otelden gelmiyor. Gerçek olan yalnızca otelin onay numarası.

Aynı yerde ikinci bir konu: partner misafirin adını ya da telefonunu düzeltince yalnızca bizim kaydımız değişiyor, tedarikçiye haber verilmiyor. Partner cevapta "güncellendi" görüyor.

- **A (tercihim):** Bildirimlerde yalnızca doğrulanmış bilgi (onay numarası) kalsın. Misafir düzeltmesinin cevabı da otele iletilmediğini söylesin. Partnerin gördüğü değiştiği için sana sormadan yapmadım.
- B: Go'daki gibi kalsın.

**Şu an:** B, Go ile aynı.
**Cevabın:**

### S25. İzleme yetkili portal kullanıcısı rezervasyon iptal edebiliyor

Portalda iki temel yetki var: `operator` ve `viewer`. `viewer` yönetim ekranlarına giremiyor, ama rezervasyon uçlarında bu ayrım yok: giriş yapmış bir `viewer` her müşterinin rezervasyonunu iptal edebiliyor, değiştirebiliyor ve yeni rezervasyon yapabiliyor. Go'ya gönderdiğim iptal isteklerinin 16'sını bir `viewer` yaptı ve kabul edildi. Tek istisna acente rezervasyonunun tek odasını iptal etmek; onu yalnızca `operator` yapabiliyor.

Sözleşme belgesi "portal oturumu operatör sayılır" diyor, yani bilinçli olabilir. İptal geri alınamadığı ve para kaybettirebildiği için yine de sormak istedim.

- **A (tercihim):** `viewer` yalnızca görür: rezervasyon yapma, değiştirme ve iptal 403 alır. Go'da da yapılırsa iki sistem aynı kalır.
- B: Go'daki gibi kalsın.

**Şu an:** B, Go ile aynı. A'yı seçersen Rust'ta küçük bir değişiklik; önce bugün `viewer` ile iptal yapan biri var mı bakmak gerekir.
**Cevabın:**

### S26. Go'da iptalin üç küçük hatası

1. İptal edilmiş bir rezervasyonun iptal ücreti sorulunca Go 500 (sunucu hatası) dönüyor. "Zaten iptal edildi" demesi beklenirdi.
2. Tek bir odanın iptal ücreti sorulurken tedarikçi "henüz işliyorum" derse Go "iptal edilip edilmediği bilinmiyor" diyor. Oysa yalnızca soru soruldu, iptal eden yok.
3. Birden çok tedarikçiye yayılan bir rezervasyonda ilk tedarikçi iptal eder, ikincisi ise artık ayarlı değilse Go düz bir hata dönüyor. Müşteri hiçbir şey olmadığını sanabilir.

- **A (tercihim):** Üçü de Go'da düzeltilsin, küçük değişiklikler.
- B: Rust'a geçişi beklesin.

**Şu an:** Rust 2 ve 3'ü doğru söylüyor. 1'de Go ile aynı; düzeltmesi partnerin gördüğü cevabı değiştireceği için sana bıraktım.
**Cevabın:**

### S27. Değişiklik sürerken rezervasyonun tamamı iptal edilebiliyor

Müşteri bir rezervasyonun tarihini değiştirirken aynı anda o rezervasyonu iptal ederse, Go tek odanın iptalini "değişiklik sürüyor" diye reddediyor ama tamamının iptalini kabul ediyor. Sonuçta eski rezervasyon iptal olur, yenisi yine de yapılır; "iptal ettim" diyen müşterinin elinde yeni bir rezervasyon kalır. Aynı şey, yeni konaklama otelin onayını beklerken de geçerli.

- **A (tercihim):** İkisi de reddedilsin: "değişiklik bitince tekrar deneyin". Otel onayı beklenirken ise serbest kalsın, çünkü o bekleyiş günler sürebilir.
- B: Bugünkü gibi kalsın.

**Şu an:** B, Go ile aynı. Partnerin gördüğü davranış değişeceği için sana bıraktım; A küçük bir ekleme.
**Cevabın:**

### S28. Değişiklik e-postası

Tedarikçi bir isteği (isim değişikliği, özel istek) çevrimiçi yapamıyorsa ona e-posta gidiyor. Go e-postayı cevabı verdikten sonra arka planda gönderiyor. Sunucu tam o anda kapanırsa e-posta gitmez; kayıtta "bekliyor" olarak kalır, kimse haber almaz.

- **A (tercihim):** Laravel'in kuyruğuna alınsın. Sunucu kapansa da e-posta gider, geçici hatada yeniden denenir. Kuyruğun iki tablosu acente sitesi geçerken eklenecek (S35); bu e-postalar da o gün taşınsın.
- B: Go'daki gibi kalsın, yalnızca "bekliyor"da kalanlar portalda gösterilsin.

**Şu an:** Go'daki gibi arka planda. Gidip gitmediği her istekte kayıtlı.
**Cevabın:**

### S29. Otele yazılan mesajlar otele gitmiyor

Partner bir rezervasyon için otele mesaj yazabiliyor. Go bu mesajı yalnızca kendi tablosuna kaydediyor; otele ya da tedarikçiye ulaştıran hiçbir kod yok. Üstelik bir saniye sonra otelin ağzından cevap uyduruyor: "Teşekkürler Ann. Otel isteğini aldı ve rezervasyona not etti." Müşteri geç giriş ya da bebek yatağı istediğinde otelin bildiğini sanıyor, oysa kimsenin haberi yok.

- **A (tercihim):** Mesaj gerçekten iletilsin (tedarikçi destekliyorsa ona, değilse operasyona e-posta ya da talep). O zamana kadar otomatik cevap "mesajınız kaydedildi, iletilecek" desin ve otelin değil bizim adımızla çıksın.
- B: Yalnızca cevabın metni düzeltilsin.
- C: Go'daki gibi kalsın.

Cevap metnini değiştirmek partnerlerin gördüğü bir şey, bu yüzden sana bırakıyorum. Aynı durum Go'da bugün de var.

**Şu an:** C, birebir Go gibi.
**Cevabın:**

### S30. Go'da onay bekleyen değişiklikler birbirini tıkayabiliyor

Tarihi değiştirilen bir rezervasyonda yeni konaklama otelin onayını bekliyorsa eskisi durur. Go dakikada bir en eski 50 bekleyen değişikliğe bakıyor ve onaylananların eski rezervasyonunu iptal ediyor. Oteli hâlâ cevap vermemiş değişiklikler de bu 50'nin içinde sayılıyor. Böyle 50 değişiklik birikirse sonrakilere hiç sıra gelmiyor: yeni konaklaması onaylanmış müşterinin eski rezervasyonu iptal edilmeden kalıyor, müşteri iki rezervasyon ödeyebilir.

- **A (tercihim):** Go'daki sorgu, oteli cevap vermemiş olanları baştan ayıklasın. Tek satırlık bir ek.
- B: Rust'a geçişi beklesin.

**Şu an:** Rust baştan ayıklıyor ve bunun testi var. booking-engine oturumuna da ilettim.
**Cevabın:**

### S31. Canlıda gerçek kullanıcı adresi sunucuya nasıl ulaşıyor?

Giriş sayfasında aynı adresten sekiz yanlış parola gelirse o adres 15 dakika bekletiliyor. Sunucunun önünde bir vekil (proxy) varsa bütün istekler onun adresinden gelir; gerçek adresi vekil ayrıca bildirir. Bu bildirimi kimden gelirse gelsin kabul etmek yanlış, çünkü isteği gönderen de uydurabilir. Go bugün uydurulanı da kabul ediyor: parola deneyen biri her denemede başka bir adres yazıp beklemeden kurtulabiliyor.

Go'nun dağıtım belgesinden öğrendiğim: en önde Cloudflare var, arkasında Dokploy'un Traefik'i, en arkada bizim sunucu. Bilmediğim, Traefik'in Cloudflare'e güvenecek şekilde ayarlı olup olmadığıydı. Çözüm Go'nun görsel servisinde duruyormuş: Traefik en azından kendisini kimin aradığını bildirir. Bu bir Cloudflare adresiyse, Cloudflare gerçek kullanıcıyı ayrı bir başlıkta söyler. Cloudflare adresi değilse, arayan kullanıcının kendisidir ve ne yazdığına bakılmaz.

- **A (tercihim):** Bu yol. Traefik nasıl ayarlı olursa olsun doğru çalışır ve hiçbir ayar gerekmez.
- B: Go'daki gibi herkesin bildirimine inanalım. Parola denemesine karşı koruma kâğıt üzerinde kalır.

**Şu an:** A. Cloudflare'in yayımladığı ağlar kodda yazılı; Cloudflare yeni bir ağ eklerse listenin güncellenmesi gerekir. IPv6'da adres yerine ağ sayılıyor, çünkü herkesin sınırsız adresi var (D160).

Kodun kapatamadığı bir yol kalıyor, Go'da da var: sunucunun asıl adresini bilen biri, Cloudflare'de çalıştırdığı kendi programıyla bizim alan adımızı atlayıp doğrudan gelebilir ve [istediği adresi yazabilir](https://developers.cloudflare.com/fundamentals/reference/http-headers/). Bunu Cloudflare'in "Authenticated Origin Pulls" özelliği kapatır: Traefik yalnız bizim sertifikamızla gelen istekleri kabul eder. Acil değil, ama canlıda açılmasını öneririm.
**Cevabın:**

### S32. Go'da Stripe tahsilatı "alınamadı" diye kaydediliyor

Acente kartla ödeyince para önce kartta tutulur, rezervasyon olunca çekilir. Para çekildiğinde Stripe cevabında kartı yalnızca bir numarayla anar; Go orada kartın ayrıntısını bekliyor ve cevabı okuyamıyor. Sonuç: para çekilmiş oluyor, bizde "çekilemedi, elle bakın" yazıyor. Stripe'ın ayrıca gönderdiği bildirim gelirse kayıt düzeliyor. Bildirim gelmezse ya da gelmeden rezervasyon iptal edilirse karta iade yapılmıyor, çünkü bizde o karttan para alınmamış görünüyor.

Bunu Go kodunu okuyarak ve [Stripe'ın belgesine](https://docs.stripe.com/api/payment_intents/object) bakarak buldum; gerçek Stripe'a bağlanıp denemedim.

- **A (tercihim):** Go'da para çekme isteğine de "kartın ayrıntısını gönder" eklensin (`expand[]=payment_method`). Tek satır; sorgulama isteğinde zaten var.
- B: Rust'a geçişi beklesin. Canlıda Stripe kullanılmıyorsa bu da olur.

**Şu an:** Rust iki cevabı da okuyor, testi var. booking-engine oturumunun bildiği kadarıyla canlıda kart ödemesi kapalı, seçilen sağlayıcı da Checkout.com; Go'nun belgeleri aynısını söylüyor. Yani bugün bundan zarar gören yok.
**Cevabın:**

### S52. Kart ödemesi açılınca ortak kredi limiti aşılabiliyor

Bir API müşterisinin acentesi de varsa ikisi tek bir limiti paylaşabiliyor. Acente kartla rezervasyon yaparken müşterinin ödediği kâr, rezervasyon daha kesinleşmeden "kullanılabilir limit" sayılıyor. O arada API müşterisi bunu harcar ve kartlı rezervasyon başarısız olursa, limit o kâr kadar aşılmış oluyor.

Go ekibi bunu biliyor ve bilerek ertelemiş, çünkü canlıda kart ödemesi kapalı. Rust aynı veritabanında aynı hesabı yaptığı için bugün o da aynı.

- **A (tercihim):** Kart ödemesi açılmadan önce iki sistemde aynı gün düzeltilsin: kartla gelen para, ancak rezervasyon kesinleşince limite eklensin.
- B: Rust'a geçiş bitince yalnız burada düzeltilsin. O zamana kadar kart ödemesi kapalı kalır.

**Şu an:** Go ile aynı. `docs/DEPLOY.md` kartların yanına bu uyarıyı koyuyor.
**Cevabın:**

### S33. Cevabı gelmeyen kart tahsilatı kendiliğinden yeniden denensin mi?

Rezervasyon oldu, karttan para çekilmesini istedik ve sağlayıcıdan hiç cevap gelmedi (bağlantı koptu). Para çekilmiş de olabilir, çekilmemiş de. Go bunu "elle bakın" diye işaretliyor ve bırakıyor; sağlayıcının bildirimi gelirse düzeliyor.

- A: Beş dakikada bir sağlayıcıya sorulsun, çekilmemişse aynı istek yeniden gönderilsin. İstek numarası aynı kaldığı için iki kez çekilmez. İnsan işi azalır.
- **B (tercihim, şimdilik):** Go'daki gibi kalsın. İki sistem aynı veritabanını kullanırken ikisi aynı şeyi yapsın; A'yı geçiş bitince ekleyelim.

**Şu an:** B.
**Cevabın:**

### S34. Değişiklikte otel geç onaylarsa ve eskisini iptal etmek artık paralıysa ne olsun?

Acente rezervasyonunu değiştiriyor, yeni otel "talep üzerine" çalışıyor ve cevabı üç gün sonra veriyor. O sırada eski rezervasyonun ücretsiz iptal süresi dolmuş olabilir. Go'nun acente tarafı eskisini yine kendiliğinden iptal ediyor ve cezayı acente ödüyor. Go'nun partner tarafı ise aynı durumda ikisini de bırakıp operasyona haber veriyor.

- **A (tercihim, şimdilik):** Go'daki gibi kalsın: eskisi iptal edilir. Misafir iki odayla kalmaz ve iki sistem aynı şeyi yapar.
- B: Ceza çıkmışsa eskisi iptal edilmesin, acenteye "karar sizin" diye haber verilsin. Acente sürprizle karşılaşmaz, ama haberi görmezse iki rezervasyonu birden öder.

**Şu an:** A.
**Cevabın:**

### S35. Acente e-postaları kalıcı kuyruğa ne zaman ve nasıl geçsin?

Acenteye giden e-postalar (rezervasyon onayı, iptal, değişiklik, kredi uyarısı, voucher paylaşımı) hazır. Her biri Laravel'in kuyruk işi olarak yazıldı, ama şimdilik Go'daki gibi aynı sunucunun içinde, arka planda çalışıyor. Sunucu tam o anda kapanırsa o e-posta gitmez. Mailgun geçici hata verirse de yeniden denenmez; günlükte "gönderilemedi" diye görünür.

Kalıcı kuyrukta ikisi de çözülür: e-posta önce veritabanına yazılır, gidene kadar durur, hatada 1 ve 10 dakika sonra yeniden denenir. Bunun için iki yeni tablo (`jobs`, `failed_jobs`) gerekiyor.

- **A (tercihim):** Tablolar acente sitesi Rust'a geçerken `own_portal` şemasına eklensin. Geçiş boyunca canlı şemayı yalnız Go değiştirdiği için bunu Go'nun küçük bir migration dosyası yapsın. Kuyruğu, aynı imajdan açılan ikinci bir küçük konteyner boşaltsın (`queue:work`). Kodda değişen bir şey yok: iki tablo, bir ayar (`QUEUE_CONNECTION=database`) ve compose dosyasına bu konteyner. S28'deki tedarikçi e-postası da aynı anda geçsin.
- B: Tablolar ayrı bir şemada dursun. Go'nun tablolarına karışmaz, ama yedek ve yetki iki yerde yönetilir.
- C: Redis kurulsun. Daha hızlı, ama bakılacak yeni bir sunucu demek; bu kadar e-posta için gerek yok.

**Şu an:** Go'daki gibi arka planda. Canlıya tablo eklemek senin onayını ister.
**Cevabın:**

### S36. Destek asistanı hangi yoldan çalışsın?

Acente sitesindeki yardım ekranında bir asistan var. Rezervasyon, iptal koşulu ve kredi sorularını acentenin kendi yetkisiyle okuyup cevaplıyor, kendisi hiçbir şey değiştirmiyor. Go bunu şirketin yapay zekâ servisine (`ai-api`) soruyor. Laravel'in de modele doğrudan bağlanan hazır bir AI desteği var.

- **A (tercihim):** Aynı servise, aynı metinlerle sormaya devam etmek. Hangi modelin kullanılacağına, anahtara ve faturaya tek yerden bakılıyor; misafir bilgisi bugün gittiği yerden başka bir yere gitmiyor. İki sistemin sorusu birebir karşılaştırılabiliyor.
- B: Laravel'in AI desteğine geçmek. Araç kullanımı ve yazarken gösterme hazır gelir. Ama bu projeye bir model sağlayıcısının anahtarı girer ve misafir bilgisinin oraya gitmesi için ayrıca karar gerekir.

**Şu an:** A. `AI_API_URL` boşsa asistan kapalıdır, yalnız destek bileti açılır. Geçidin arkasındaki model değişirse burada değişen bir şey olmaz.
**Cevabın:**

### S37. Anlaşmazlık ve biletleri Salesforce'a hangi sistem taşısın?

Acentenin açtığı her anlaşmazlık ve destek bileti Salesforce'ta bir Case oluyor. Üç dakikada bir yeni Case'ler açılıyor, yorum ve dosyalar gönderiliyor, ekibin cevabı ve durumu geri alınıyor. Aynı veritabanında iki sistem birden yaparsa ekip bazı yorumları iki kez görür.

- **A (tercihim):** Rust'ta kapalı gelsin (`RETAIL_CASES=off`). Acente sitesi Rust'a geçtiği gün önce Go'da kapatılsın, sonra burada açılsın. Kayıtlar veritabanında beklediği için arada bir şey kaybolmaz.
- B: Go'da kalsın, Rust hiç yapmasın. Go kapanınca yine gerekecek.

Tedarikçiyle çözülecek işler bu ayara bağlı değil: tedarikçide açık kalan rezervasyonlar ve artan fiyatlar rezervasyon takibinin parçası, o yüzden onları `BOOKING_RECONCILE` açıp kapatır.

**Şu an:** Yazıldı, kapalı. Go'da bu işin kendi kapatma ayarı yok: Salesforce bilgileri varsa çalışıyor. Yol haritasının 8. bölümündeki 5. madde bu yüzden gerekli. Gerçek Salesforce'a hiç bağlanılmadı; açmadan önce deneme ortamında (sandbox) bir kez denenmeli.
**Cevabın:**

### S38. Giriş sayfası, girişten sonra başka siteye götürebiliyor

Giriş sayfası, girişten sonra kullanıcıyı bağlantıdaki `next` adresine götürüyor. Yalnız kendi sitemize izin vermesi gerekiyor, ama kontrol sadece ilk iki harfe bakıyor. `/login?next=/\baska-site.com` yazılınca tarayıcı ters bölüyü düz bölü sayıyor ve başka siteye gidiyor. Birisi bir acenteye ya da bir operatöre bizim gerçek adresimizle başlayan bir bağlantı gönderip girişten sonra kendi sahte sayfasına düşürebilir ve orada parola ya da kart isteyebilir.

**Düzeltme (25 Aralık):** Önce yalnız acente sitesi etkileniyor demiştim, yanlıştı. **Operatör portalının giriş sayfasında da aynı açık var.** Portalda sunucu bu adresi sayfaya yönlendirirken doğru denetliyor, ama bağlantı doğrudan giriş sayfasına verilirse denetim yine sayfadaki aynı kısa kontrole kalıyor.

- **A (tercihim):** Go'da `web/retail/login.js` ve `web/login.js` içindeki kontroller düzeltilsin: adres tarayıcıya hesaplatılsın, sitemizin dışına çıkıyorsa ana sayfaya gidilsin. İki dosyada üçer satırlık iş.
- B: Rust'a geçişi beklemek. O zamana kadar açık kalır.

**Şu an:** Rust'ta sunucu böyle bir bağlantıyı iki sitede de daha sayfa açılmadan temizliyor. Ekran dosyaları Go'dan olduğu gibi geldiği için dosyaların kendisini burada değiştirmedim.
**Cevabın:**

### S39. Kaydedilen tedarikçi giriş bilgisini kim denesin

Portalda bir tedarikçinin kullanıcı adı ve parolası kaydedilince Go hemen bir bağlantı kuruyor (tedarikçiye istek göndermeden) ve hesap listesinde "bağlantı hazır" ya da "kurulamadı" yazıyor. Tedarikçiye bağlanan kod bu projede olmayacağı için burada böyle bir bağlantı kurulmuyor.

- **A (tercihim):** Kayıt burada kalsın: şifreleme, zorunlu alanlar, kimin ne zaman baktığının kaydı. "Bağlantı hazır mı" bilgisini, bağlantıları tutan tedarikçi servisi versin; o servis kurulunca listeye eklenir.
- B: Giriş bilgilerinin tamamı tedarikçi servisine taşınsın, portal oraya sorsun. Parolalar tek yerde durur ama servis hazır olmadan portal ekranı çalışmaz.

**Şu an:** A. Zorunlu alanlar burada denetleniyor, listedeki bağlantı durumu boş geliyor.
**Cevabın:**

### S40. Bir kurumun operatörü başka kurumun rezervasyonunu değiştirebiliyor

Portaldaki rezervasyon sayfası, satır ekleme ve değiştirme, otel onay numarası, fiyat anlaşmazlıkları, müşteri istekleri ve webhook listesi kuruma bakmıyor: tedarikçi yetkisi olan her operatör bütün kurumların rezervasyonlarını görüyor ve değiştirebiliyor. Yalnız "sonucu belli olmayan oda iptalleri" kuruma göre sınırlı. Bugün tek kurum çalıştığı için bir zararı yok; ikinci bir kurum eklenince misafir adları ve fiyatlar karşı tarafa açılır.

- **A (tercihim):** Oda iptallerindeki kural her yere gelsin: operatör, satırlarından birinin tedarikçisi kendi kurumunun olan rezervasyonları görsün. Platform sahibi hepsini görmeye devam etsin. İkinci kurum açılmadan önce yapılması yeterli.
- B: Rezervasyon, onu yapan müşterinin ya da acentenin kurumuna ait sayılsın.
- C: Böyle kalsın.

**Şu an:** C, Go'daki gibi. Kuralın iki serviste birden değişmesi gerekir, yoksa geçişte aynı operatör iki farklı liste görür.
**Cevabın:**

### S41. Her operatör bütün kurumların oturum günlüğünü okuyabiliyor

Oturum günlüğü, bir aramada ya da rezervasyonda tedarikçiyle konuşulan her şeyi tutuyor: misafir adları, fiyatlar, tedarikçinin cevapları. Go'da tedarikçileri görme yetkisi olan herkes bütün kurumların oturumlarını listeleyip indirebiliyor. S40 ile aynı konu: bugün tek kurum olduğu için zararı yok.

- **A (tercihim):** S40 ile birlikte çözülsün: operatör yalnız kendi kurumunun oturumlarını görsün, platform sahibi hepsini. Günlükte her oturumun kurumu zaten yazılı.
- B: Böyle kalsın.

**Şu an:** B, Go'daki gibi.
**Cevabın:**

### S42. Kurumu değişen geliştiricinin anahtarı

Geliştirici hesabına bir deneme anahtarı veriliyor ve anahtar verildiği kuruma yazılıyor. Hesap sonra başka kuruma taşınırsa eski anahtar eski kurumun adına çalışmaya devam ediyor. Anahtar yalnız deneme kipinde, yani gerçek rezervasyon yapamaz.

- **A (tercihim):** Taşınan hesabın anahtarları iptal edilsin, yeni kurumda yenisi verilsin.
- B: Böyle kalsın; elle iptal edilir.

**Şu an:** B, Go'daki gibi.
**Cevabın:**

### S43. Onaylanan çiftin bir oteli bu arada başka bir otele katılmışsa ne olsun?

Eşleme kuyruğu "A ile B aynı otel mi?" diye soruyor. Operatör cevap verene kadar A, başka bir kararla C oteline katılmış olabilir. Go bu durumda hiçbir şey birleştirmiyor, ama çifti "kabul edildi" diye kaydediyor ve sayfa da birleştirildiğini söylüyor.

- **A (tercihim):** Birleştirilmesin, operatöre nedeni söylensin ve çift kuyruktan çıksın. B ile C gerçekten benziyorsa bir sonraki eşleme çalışması o çifti kendisi önerir.
- B: A'nın katıldığı otel izlensin ve B onunla birleşsin. Bir adım kazandırır, ama operatör C'yi hiç görmemiş olur ve birleştirme geri alınamaz.
- C: Go'daki gibi kalsın.

**Şu an:** A.
**Cevabın:**

### S44. Tedarikçinin içeriği gelince eşlemeyi kim başlatsın?

Yeni gelen otelleri öteki tedarikçilerdekiyle eşleyen iş Go'da elle başlatılıyordu. 27 Aralık 2026'da Go'da karar değişti: içerik senkronu sonuna kadar gelince eşleme kendiliğinden başlıyor, hangi tedarikçilerin karşılaştırılacağı da artık bir listeden değil, oteli olan tedarikçilerden çıkıyor. Rust da aynı kurala geçti: zincirin tamamı `match:all`, tek tedarikçi için `match:all --supplier KOD`. İçeriği gelmiş ama eşlenmemiş tedarikçi portalda uyarı olarak görünüyor.

Açık kalan: içerik senkronu bu projede değil (S14), yani bizim sunucu senkronun bittiğini kendiliğinden bilmiyor.

- **A (tercihim):** Senkronu yapan iş, sonunda `match:all --supplier KOD` komutunu ayrı bir kapsayıcıda başlatsın. Go bugün böyle çalışıyor; Go ayakta kaldıkça yapılacak bir şey yok.
- B: Bizim sunucu düzenli aralıkla bakıp bekleyen tedarikçi görürse işi kendisi başlatsın. Kimseye bağlı kalmaz, ama saatler süren iş aramaların çalıştığı sunucunun işlemcisini ve belleğini kullanır.

**Şu an:** A. Senkronu tedarikçi servisi devralınca bu komutu onun başlatması gerekecek.
**Cevabın:**

### S45. Portal ile partner API aynı adreste ve aynı kapıda mı kalsın?

Go'da portal ekranları ve partner API aynı adresten (`engine…`) ve aynı kapıdan (8080) çalışıyor; yalnız gRPC'nin kapısı ayrı (9090). Partnerler bu adrese göre bağlandı, portal ekranları da partner API'yi kendi adresinden çağırıyor.

- **A (tercihim):** Bugünkü gibi kalsın. Sunucu `/client/v1` ve `/api/v1` isteklerini Laravel'e dokundurmadan kendi yazdığımız partner API'ye verir.
- B: İki ayrı kapı olsun, hangi isteğin nereye gideceğine Traefik karar versin. Dağıtım ayarı büyür, geri dönüş zorlaşır.

**Şu an:** A. Daha önce partner API'ye ayrı bir kapı (8081) açmıştım, kaldırdım: bir HTTP kapısı ve gRPC kapısı kaldı. Dokploy'daki yönlendirmeler olduğu gibi kullanılabilir.
**Cevabın:**

### S46. Laravel'in hazır React ekran altyapısı projede kalsın mı?

Proje Laravel'in React'li başlangıç paketiyle kuruldu. Bütün ekranlar ise Go'nun sayfaları olarak geldi (düz HTML ve JavaScript), yani bugün React ile yazılmış tek bir ekran yok. Karşılama sayfasını sildim, altyapı duruyor.

- **A (tercihim):** Dursun. Yeni ekranlar React ile yazılır, eskileri zamanla ve gerektikçe taşınır. Durmasının çalışan sunucuya bir maliyeti yok.
- B: Silinsin. Proje küçülür, derlemede Node gerekmez; ileride istenirse yeniden kurulur.
- C: Go kapandıktan sonra bütün ekranlar React'e çevrilsin. Ayrı ve büyük bir iş olur.

**Şu an:** A.
**Cevabın:**

### S47. Ölçümleri ne toplasın?

Rust'a geçmenin asıl nedeni bellek. Canlıda gerçekten daha iyi olduğunu göstermek için iki sistemin belleği, hızı ve hataları aynı yerde zaman içinde toplanmalı. Go'da bu sayıları gösteren bir sayfa var (`/metrics`), ama yalnız portala giriş yapan biri elle açıp o anı görebiliyor; geçmişi tutan bir şey yok.

- **A (tercihim):** Dokploy'daki sunucuya küçük bir toplayıcı (Prometheus ve ekranı Grafana) kurulsun. Rust'ın sayfası bir programın token'ıyla da okunuyor ve Go ile aynı adları kullanıyor, yani ikisi tek grafikte görünür. Go'nun belleğini sunucunun kendi ölçümü verir.
- B: Sentry kullanılsın. Laravel oraya yavaş istekleri ve hataları ayrıntısıyla gönderebiliyor, kurulum gerekmez ama ücretli ve bellek grafiği vermez.
- C: Şimdilik elle bakılsın.

**Şu an:** Rust'ta sayfa hazır: istek süreleri, tedarikçi süreleri ve hataları, aramanın aşamaları, veritabanı bağlantıları, bellekte duran teklifler ve programın belleği. Toplayan bir şey yok.
**Cevabın:**

### S48. Oteller için fotoğraf, bina ve harita bilgisi canlıda toplansın mı?

İki tedarikçinin kaydı aynı otel mi diye bakarken ad, adres, telefon ve konumdan başka üç şey daha kullanılabiliyor: iki kaydın fotoğrafları aynı mı, ikisi aynı binada mı duruyor, haritada aynı yer mi. Go'da bunları toplayan işler var, Rust'ta da artık var (`evidence:…` komutları). Elimizdeki kopyada bu tablolar boş; canlıda bir kez bile çalıştırılıp çalıştırılmadığını bilmiyorum.

- **A (tercihim):** Rust'ın canlıdaki ilk eşleme çalışmasından önce, yalnız onay bekleyen çiftlerdeki oteller için toplansın. İşe en çok orada yarıyor. Kopyada bekleyen 1.580 çiftte 2.395 otel var, bu en çok 29 bin küçük fotoğraf demek. İş saniyede en çok 50 fotoğraf indirdiği için yaklaşık on dakika sürer. Bina ve yerler, açık bir haritadan (Overture) ülke ülke indirilen dosyayla gelir.
- B: Bütün katalog için toplansın. Canlıdaki 785 bin otelde yalnız fotoğraflar yaklaşık iki gün sürer ve tedarikçilerin fotoğraf sunucularını yorar.
- C: Hiç toplanmasın, eşleme bugünkü bilgilerle karar versin. Operatöre daha çok çift kalır.

Haritadaki yer için Google'a da sorulabiliyor (`--google`). Go'nun notuna göre bizim kullandığımız soru türü ücretsiz, ama bir Google anahtarı gerekiyor ve Google yalnız yerin kimliğini saklamamıza izin veriyor. Bence önce açık harita yeter.

**Şu an:** Komutlar hazır, hiçbiri kendiliğinden çalışmıyor.
**Cevabın:**

### S49. Otel listesi eşleştirirken yapay zekâya uygulamanın kendisi mi sorsun?

Yeni bir tedarikçi otel listesini gönderince, bu listeyi bizim otellerle eşleştirip Excel çıkaran bir komut var (`match:hotel-list`). Kendi puanlaması çoğu oteli buluyor. İki yerde bir yapay zekâdan ikinci görüş isteniyor: aynı otel mi diye isimleri okuması ve emin olunmayanları webde araması. Go'da da Rust'ta da bugün şöyle işliyor: komut soruları dosyalara yazıyor, biri bu dosyaları bir yapay zekâ aracına veriyor, cevap dosyalarını klasöre koyuyor ve komutu yeniden çalıştırıyor.

- **A (tercihim):** Şimdilik böyle kalsın. Yılda birkaç kez yapılan bir iş; ne sorulduğu ve ne cevap geldiği dosyalarda görünüyor, sunucuda bir yapay zekâ anahtarı gerekmiyor.
- B: Uygulama Laravel'in yapay zekâ bölümüyle modele kendisi sorsun. Tek komutla biter. Anahtar, harcama sınırı ve yarıda kalan işin devamı gerekir. 5.862 otellik bir liste yaklaşık 24 uzun soru demek.
- C: Yalnız ilk görüşü uygulama sorsun, web araması dosyayla kalsın. Web aramasının sağlayıcı şartları ayrıca karışık: Google Places, Brave ve Foursquare bulduklarını saklamamıza izin vermiyor.

Sık liste gelmeye başlarsa C'ye geçmek kolay, soru ve cevapların biçimi hazır.

**Şu an:** A. Komut hiçbir yapay zekâya bağlanmıyor.
**Cevabın:**

### S50. Eşlemenin ne kadar doğru olduğunu ölçen araç ne zaman taşınsın?

Go'da eşleme işlerinden ayrı bir ölçüm aracı var (`make audit`). Bizim birleştirdiğimiz otelleri, başka projelerin tuttuğu büyük bir eşleme tablosuyla karşılaştırıp doğruluk oranını veriyor; portaldaki "son ölçüm" kartı onun sonucunu gösteriyor. Yaklaşık 5.100 satır, müşteriye giden hiçbir işte kullanılmıyor. Karşılaştırdığı tablo yalnız canlı veritabanında, bu yüzden burada deneyemem.

- **A (tercihim):** Şimdilik Go'da kalsın. İki sistem aynı tabloları kullandığı için Go'daki araç, Rust'ın birleştirdiklerini de ölçer. Portaldaki kart Rust'ta da çalışıyor. Eşleme kuralları Rust'ta ilk kez değiştirileceği zaman, en geç Faz 8'de taşınır.
- B: Hemen taşınsın. Canlı tablonun bir örneğini vermen gerekir.
- C: Taşınmasın. Eşleme kuralları bir daha değişmeyecekse olur, bence riskli.

**Şu an:** A.
**Cevabın:**

### S51. Program nerede derlensin?

Go'nun programını Dokploy, canlı sunucunun üzerinde derliyor. Go küçük olduğu için bu bugün sorun değil. Rust'ın derlemesi çok daha ağır: bu bilgisayarda, sekiz çekirdekle, ilk derleme 5 dakika sürdü, 3,5 GB bellek ve 4 GB disk istedi. Kodda bir değişiklikten sonraki derleme 1,5 dakika. Bunu müşterilere hizmet eden sunucuda yapmak o sırada bütün servisleri yavaşlatabilir; bellek yetmezse sunucu bir programı kapatabilir.

- **A (tercihim):** GitHub derlesin (GitHub Actions) ve hazır imajı GitHub'ın kapalı imaj deposuna koysun. Dokploy yalnızca hazır imajı indirir. Sunucuya yük binmez, geri dönmek eski imajı seçmek kadar kolaydır. Bedeli: derleme dakikaları ve Dokploy'a yalnız okuma yetkisi olan bir anahtar vermek.
- B: Bugünkü gibi sunucuda derlensin. Yeni bir hesap ya da anahtar gerekmez, ama her deploy sunucuyu yorar.
- C: Derleme için ayrı, küçük bir sunucu olsun. Yük binmez, ama bakılacak bir makine daha olur.

**Şu an:** Kurulum dosyaları hazır (`Dockerfile`, `docker-compose.yml`, `docs/DEPLOY.md`) ve üç seçenekte de çalışır. İmajı x86 ve ARM için derledim, compose dosyasıyla ve gerçek Traefik'in arkasında çalıştırdım: iki sitenin sayfaları, giriş ve gRPC çalışıyor, boştayken yaklaşık 40 MB bellek tutuyor. GitHub'a hiçbir şey koymadım, hiçbir yere kurulum yapmadım.
**Cevabın:**

### S53. Partnerlere hız sınırı konsun mu?

Bugün bir partner dakikada istediği kadar istek gönderebiliyor. Onun programındaki bir hata ya da bütün otelleri tarayan bir işi, sunucuyu ötekiler için de yavaşlatabilir. API belgesinde "çok istek gönderdin, yavaşla" cevabı (429) yazılı, ama Go bunu partnerlere hiç vermiyor.

- **A (tercihim):** Sınır hazır dursun, kapalı kalsın. Müşteriler geçtikten sonra gerçek sayılara bakılsın (sunucunun günlüğünde her isteğin kimden geldiği yazıyor), en yoğun partnerin birkaç katı bir değer konsun ve partnerlere önceden haber verilsin.
- B: Baştan bir değer konsun, örneğin dakikada 600 istek. Koruma ilk günden başlar, ama bugün en yoğun partnerin kaç istek gönderdiğini bilmiyorum, onu da kesebilir.
- C: Hiç konmasın.

Sınır her anahtar için ayrı sayılır, REST ve gRPC birlikte. Fiyat teyidi, rezervasyon, değişiklik ve iptal ne sayılır ne geri çevrilir: orada bekleyen bir misafir vardır ve geciken bir iptal para kaybettirir.

**Şu an:** A. Ayarı `PARTNER_REQUESTS_PER_MINUTE`; 0 "sınır yok" demek ve varsayılan bu.
**Cevabın:**

### S20. Görselleri kim sunsun?

Go'da `IMAGE_CDN_MODE=rewrite` ayarı açıksa partnerler otel görsellerini tedarikçinin değil bizim adresimizden alıyor. Görseli ilk isteyen için tedarikçiden indirip diskte saklıyoruz. Yalnız portaldaki listede adresi olan partnerler açabiliyor, kimin ne kadar indirdiği sayılıyor.

- **A (tercihim):** Rust da sunsun. Taşınmazsa Go yalnız bunun için ayakta kalırdı.
- B: Go sunmaya devam etsin.

**Şu an:** A yazıldı, Go'daki gibi kapalı. İki servis aynı anahtarla imzaladığı için biri ötekinin verdiği bağlantıyı açabiliyor; liste ve sayaçlar da ortak. Klasörleri ayrı (burada en çok 20 GB, ayarı var). Ayrıldığım yerler D159.

Bir bilgi gerekiyor: canlıda bu ayar ne? booking-engine oturumu da bilmiyor.
**Cevabın:**

### S21. Bellek ayırıcı seçimi

Rust programı belleği bir "ayırıcı" üzerinden alıyor. Hangisini seçtiğimiz hem kullanılan belleği hem de servisin haftalar içinde büyüyüp büyümediğini belirliyor. Laravel projeyi mimalloc ile kuruyor.

27 Aralık 2026'da dördü Linux'ta yan yana, aynı yükle denendi: beş kez "yoğun, çok yoğun, sakin, sessiz" dönemi, her birine 46.600 arama, hiç hata yok.

| | İlk yoğun dönem | Beşinci yoğun dönem | Sonunda, sessizken | En yavaş %1'in başladığı süre |
|---|---|---|---|---|
| **jemalloc** | 157 MB | 163 MB | 153 MB | 147 ms |
| Sistemin kendisi, 2 bölgeyle | 142 MB | 169 MB, büyüyor | 169 MB | 163 ms |
| Sistemin kendisi | 205 MB | 222 MB, büyüyor | 222 MB | 175 ms |
| mimalloc | 237 MB | 272 MB, büyüyor | 257 MB | 172 ms |

- **A (seçtiğim):** jemalloc. Büyümeyen ve yük geçince belleği geri veren tek seçenek. Rust'ı seçme sebebimiz de buydu.
- B: Sistemin kendisi. Önce bunu önermiştim; tek ölçümde en az yeri o tutuyordu, ama turdan tura büyüyor ve aldığını geri vermiyor.
- C: mimalloc kalsın. Her ölçümde en çok yer tutan o.

**Şu an:** A uygulandı.
**Cevabın:**

---

## Yol haritasındaki açık kararlar

### S8 (K8). Hatalı istekte dönen açıklama metni

Partner yanlış tipte bir alan gönderirse Go'nun cevabında Go kodunun iç tip adları geçiyor.

- **A (tercihim):** HTTP kodu, hata kodu ve hangi isteğin kabul edildiği birebir aynı kalır; yalnızca bu açıklama metni değişir.
- B: Metinler de birebir taşınır. Rust'ta Go tip adlarının elle tutulan bir listesi gerekir.

**Şu an:** A ile yazıldı.
**Cevabın:**

### S9 (K5). Portal ve retail arayüzü

- **A (tercihim):** Mevcut arayüz dosyaları aynen kalır, arkasındaki uçlar taşınır.
- B: Inertia + React ile baştan yazılır.

**Şu an:** ÖNERİMLE İLERLEDİM. Acente sitesinin ekranları olduğu gibi alındı ve Rust'tan sunuluyor; Go'da değişince tek komutla yenileniyor. Portal ekranları da aynı yolla geldi.
**Cevabın:**

### S10 (K6). Arama teklifleri nerede dursun

- **A (tercihim):** Önce sunucunun belleğinde (bugünkü gibi, ama yaklaşık 3,5 kat az yer), sonra Postgres'te hafif bir tablo.
- B: Redis.

**Şu an:** Bellekte ve sayısı sınırlı. Hepsi tek yerde duruyor (`crates/search/src/registry.rs`), Postgres'e geçmek Faz 8'in işi.
**Cevabın:**

### S18. Saklanan aramada ne kadar otel içeriği dursun

Portalda bir arama 10 dakika saklanıyor. İçinde artık en çok yeri teklifler değil, otel ve oda içerikleri tutuyor (ölçümde arama başına yaklaşık 2,5 MB, gerçek odalarla daha fazla).

- A: Go'daki gibi, aramadaki bütün otellerin bütün odaları yüklensin.
- **B (tercihim):** Yalnızca teklif gelen odaların içeriği yüklensin.
- C: B'ye ek olarak içerik aramalar arasında paylaşılsın. En az bellek, ama içerik değişince tazeleme gerekir. Gerçek veriyle ölçtükten sonra bakmak isterim.

**Şu an:** B. İçerik, tedarikçiler cevap verdikten sonra ve yalnızca teklif gelen odalar için okunuyor. Cevaplar Go ile aynı kaldı (549 aramada sıfır fark).
**Cevabın:**

### S11 (K7). Repo dili

- **A (tercihim):** Kod, yorumlar ve teknik belgeler İngilizce; yol haritası ve bu dosya Türkçe.
- B: Bütün belgeler Türkçe.

**Şu an:** A.
**Cevabın:**

---

## Sormadan verdiğim, bilmen gereken kararlar

Go'dan bilerek ayrıldığım yerler. İtirazın yoksa bir şey yapman gerekmiyor.

| No | Karar | Neden |
|---|---|---|
| D1 | Partner anahtarları `API_CLIENTS` ayarından veritabanına aktarılırken kurum adı yazılıysa Rust o kurumu kullanır, tanımıyorsa hiçbirini aktarmaz. Go adı okuyup 1 numaralı kurumu kullanıyor. | Yanlış kuruma rezervasyon yazılmasını önler |
| D2 | Tedarikçi şifre anahtarı yoksa ya da günlük klasörü açılamıyorsa Rust hiç açılmaz. Go açılıp sonra hata veriyor. | Eksik ayar ilk dakikada görülür |
| D3 | Portala girişte veritabanı hatası olursa cevap 500. Go 401 veriyor. | Kullanıcı "şifrem yanlış" sanmasın |
| D4 | Partner API'sinde bozuk istek satırı ve başlıklar yine 400 alır ama açıklama metni boştur. 400 KB'tan uzun başlık Rust'ta 431 ile reddedilir, Go 1 MB'a kadar kabul ediyor. | Bunları HTTP kütüphanesi bizden önce karşılıyor; böyle bir isteği gerçek bir istemcinin göndermesini beklemiyorum |
| D5 | Tedarikçi sormadığımız bir otel için fiyat gönderirse o fiyat atlanır. Go o tedarikçinin bütün cevabını atıyor. | Tek yanlış satır yüzünden diğer oteller kaybolmasın |
| D6 | Tedarikçi kodunda beklenmedik bir çökme olursa yalnızca o çağrı başarısız sayılır. Go'da bütün servis kapanır. | Tek hata herkesi etkilemesin |
| D7 | Destinasyon metni aranırken veritabanı hatası olursa arama hata döner. Go hatayı yutup metni başka anlamda aramayı deniyor. | Yanlış yerin otelleri gösterilmesin |
| D8 | Yazarken öneride, adı ve otel sayısı aynı olan iki şehirden ülkesi bilinmeyen sonda gelir. Go'da sıra rastgele. | Aynı metin her seferinde aynı listeyi versin |
| D9 | Bizim otel kimliğimizin arkasındaki kayıt aranırken veritabanı hatası olursa cevap 500. Go 404 veriyor. | Partner var olan bir oteli "yok" sanmasın |
| D10 | Rezervasyon başladıktan sonra müşteri bağlantıyı kesse de iş sonuna kadar gider. Go'da çoğu tedarikçide yarıda kesilir. | Tedarikçi rezervasyonu yapmış olabilir; birinin bunu yazması gerekir |
| D11 | Tedarikçinin son teyidi "bununla rezervasyon yap" bilgisini boş gönderirse sipariş hiç gönderilmez, müşteri reddedildi cevabı alır. Go boş bilgiyle gönderiyor. | Neyin istendiği belli olmayan bir sipariş gitmesin |
| D12 | Teklif anahtarının başındaki ve sonundaki boşluklar her zaman atılır. Go rezervasyon yaparken onları atmıyor ve "teklif yok" diyor. | Boşluk yüzünden rezervasyon kaybedilmesin |
| D13 | Tedarikçi rezervasyona tanımadığımız bir durumla cevap verirse, başarısızlık sebebine o durumun adı yazılır. Go boş yazıyor. | Operasyon neye bakacağını bilsin |
| D14 | Rezervasyon listesinde okunamayan bir tarih gönderilirse "tarih YYYY-AA-GG olmalı" cevabı döner (400). Go "sunucu hatası" (500) dönüyor. | Hata isteği gönderende, bizde değil |
| D15 | Misafir düzeltmesi yazılmadan hemen önce rezervasyon kilitlenip yeniden okunur. Bu arada iptal edildiyse düzeltme reddedilir, aynı anda gelen iki düzeltme birbirini silmez. Go baştaki okumasını olduğu gibi geri yazıyor. | Kapalı kayıt değişmesin, düzeltme kaybolmasın |
| D16 | Bellekte tutulan test fiyat teyitleri üst sınıra (20.000) gelince süresi en yakın olan düşer. Go rastgele onda birini siliyor. | Yeni yapılan test kaybolmasın |
| D17 | İptal başladıktan sonra müşteri bağlantıyı kesse de iş sonuna kadar gider. Go bütün rezervasyonun iptalini tedarikçiye sorarken yarıda kesebiliyor; o zaman rezervasyon "sonucu bilinmiyor" olarak kilitli kalabiliyor. | Tedarikçi iptal etmiş olabilir; birinin bunu yazması gerekir (D10'un aynısı) |
| D18 | Tedarikçiye sorulan iptal ücretinin denetim kaydı yazılamazsa müşteri yine fiyatı alır, hata günlüğe düşer. Go soruyu başarısız sayıyor. | Kayıt sorunu müşterinin cevabını engellemesin |
| D19 | Aynı rezervasyona aynı anda gelen iki iptalden geç kalanı "zaten işleniyor" ya da ilkinin sonucunu alır. Go bazen "sunucu hatası" (500) dönüyor. | Müşteri iptalin başarısız olduğunu sanmasın |
| D20 | Tedarikçi bir değişikliği çevrimiçi reddederse operasyonun gördüğü kayda tedarikçinin söylediği de yazılır. Go yalnızca hatanın türünü yazıyor. | Operasyon nedenini bilsin; partner bu metni görmüyor |
| D21 | Mailgun'a istek daha basit bir biçimde gidiyor (içerik aynı). Ek, bilgi ve gizli alıcı henüz desteklenmiyor; böyle bir e-posta sessizce eksik gitmez, hata verir. | Bugünkü e-postaların hiçbirinde bunlar yok |
| D22 | Otele yazılan mesajda gönderen adı 128 karakterden uzunsa istek "ad en fazla 128 karakter" diye reddedilir (400). Go "sunucu hatası" (500) dönüyor. | Hata isteği gönderende, bizde değil |
| D23 | Bir partnerin webhook imza anahtarı okunamazsa yalnızca onun bildirimleri bekler. Go'da böyle tek bir anahtar bütün partnerlerin bildirimlerini durduruyor. | Bir partnerin sorunu ötekileri etkilememeli |
| D24 | Tedarikçiden gelen otel onay numarası ile rezervasyonun "onaylandı" olması birlikte yazılır; ya ikisi ya hiçbiri. Go ikisini ayrı ayrı yazıyor. | Arada bir hata olursa kayıt yarım kalmasın |
| D25 | Deneme amaçlı tedarikçi bildiriminde onay numarası 255, gönderen adı 128 karakterden uzunsa istek reddedilir (400). Go "sunucu hatası" (500) dönüyor. | Hata isteği gönderende |
| D26 | Partnerin sunucusuna bağlanılamadığında kayıttaki açıklamanın "connection failed:" sonrasındaki kısmı başka kelimelerle yazılır. | Metin kullanılan ağ kütüphanesinden geliyor |
| D27 | Webhook gönderimi burada kapalı başlar, ayarla açılır (`PARTNER_WEBHOOK_DELIVERY=on`). Go'da açık başlıyor. | Go çalışırken ikisi birden göndermesin; geçişte biri kapanıp öteki açılacak |
| D28 | Askıdaki rezervasyonların takibi burada kapalı başlar, ayarla açılır (`BOOKING_RECONCILE=on`). Go'da açık başlıyor. | Aynı işi iki servis birden yapmasın; geçiş günü biri kapanıp öteki açılacak |
| D29 | Cevabı gelmeyen rezervasyonlar tedarikçilere aynı anda sorulur. Go tek tek soruyor; yavaş bir tedarikçi sıradakileri bekletiyor ve başka bir sunucu aynı rezervasyonu ikinci kez sorabiliyor. | Müşteri sonucu daha çabuk öğrensin |
| D30 | Ne zaman sorulacağı yazılmamış açık bir rezervasyon hemen sorulur. Go onu hiç sormuyor. | Kimsenin fark etmediği bir kayıt sonsuza kadar askıda kalmasın |
| D31 | Rezervasyonun tamamı iptal edilirken aynı anda tek odasının iptali de istenirse, oda için her zaman "iptal sürüyor" denir. Go nadiren "böyle bir rezervasyon yok" (404) diyebiliyor. | Rezervasyon ortada; para hesabı iki tarafta da doğru, yalnız cevap yanıltıcı |
| D32 | Alt acentenin yarım kuruştan küçük ödemesi reddedilir (400). Go deftere sıfır tutarlı bir ödeme satırı yazıyor. | Sıfır tutarlı ödeme bir şey ifade etmiyor |
| D33 | Retail'de listenin "başından öncesi" istenirse ilk sayfa döner; Go bir listede "sunucu hatası" (500) veriyor. Adresin sonundaki fazladan `/` önemsenmez; Go "yok" (404) diyor. Aynı ayar iki kez yazılırsa sonuncusu geçer, Go'da ilki. | İlki Go'nun hatası, ötekiler Laravel'in davranışı; kendi ekranlarımız böyle istek göndermiyor |
| D34 | Süresi dolmuş ya da bozuk retail oturumunun çerezi tarayıcıdan silinir. Go yalnızca kullanıcısı artık giremeyen oturumda siliyor. | İşe yaramayan çerez her istekte yeniden gelmesin |
| D35 | Retail aramasında tarih yazılmazsa cevap, aramanın gerçekten kullandığı tarihleri gösterir. Go boş gösteriyor, ama aynı tarihlerle arıyor. | Acente hangi gece için fiyat gördüğünü bilsin |
| D36 | Aynı otel birkaç tedarikçide varsa sayfası en ucuz fiyatı verenin bilgisini gösterir. Otel listenin ilk 200'ünden düşerse Rust yine en yeni sonuca bakar, Go otelin son gösterildiği ana. | Tek kural olsun; fark çok seyrek görülür |
| D37 | Retail'e bozuk bir istek gönderilirse "malformed JSON body:" sonrasındaki açıklama başka kelimelerle yazılır. | Metin kullanılan JSON kütüphanesinden geliyor |
| D38 | Acente rezervasyon listesinde okunamayan bir tarih "tarih YYYY-AA-GG olmalı" (400) der. Go "sunucu hatası" (500) veriyor. | Hata bizde değil, istekte |
| D39 | Listede aranan metindeki `%` ve `_` düz karakter sayılır. Go'da bunlar "her şey" anlamına geliyor. | `a_b` yazan kişi `a_b` arıyor |
| D40 | Sonucu bilinmeyen acente rezervasyonuna her dakika bakılır. Go sonucu öğrendiği anda, kaçırırsa 5 dakikada bir yazıyor. Rezervasyonu açan kişi iki tarafta da en yeni durumu görür. | Tek yol olsun; en fazla bir dakika gecikir, para zaten ayrılmış durumda |
| D41 | Teyitte tedarikçinin son iptal saati UTC yazılır. Go aynı anı tedarikçinin saat farkıyla yazıyor. | Aynı an; öteki bütün saatler zaten UTC |
| D42 | Acentenin iptal cevabındaki kesinti kuruşa yuvarlanır. Go bazen `0.10000000000000009` gibi bir sayı yazıyor. | Aynı tutar, okunur hâli |
| D43 | Kart sağlayıcısı ayarlanmamışsa kartla ödenmiş rezervasyon iptal edilemez, nedeni söylenir. Go iptal ediyor ama karta hiçbir şey iade etmiyor; bunu yalnız acenteye giden e-postadaki "0.00" gösteriyor. | Sessizce kaybolan iade, geciken iptalden kötü; ayar yazılınca iptal edilir |
| D44 | Operatörün iptali acenteye yansıtılırken para yazılamazsa rezervasyon eski durumuna döner ve yeniden denenebilir. Go bazı durumlarda onu "iptal ediliyor" hâlinde bırakıyor, elle düzeltmek gerekiyor. | Krediyle ödenmişte hiçbir şey yazılmamış demektir, ikinci kez iade riski yok |
| D45 | Sunucu ödemenin ortasında kapanırsa yarım kalan ödeme 10 dakika sonra tamamlanır: rezervasyon olduysa para çekilir, olmadıysa kart serbest bırakılır. Go, sunucunun hangi anda kapandığına göre bu ödemelerin bir kısmına bir daha dönmüyor. | Ya biz parayı alamıyoruz ya da müşterinin kartı günlerce tutulu kalıyor |
| D46 | Sonucu sonradan öğrenilen rezervasyonda da önce para çekilir, sonra "onaylandı" yazılır. Go orada tersini yapıyor. | Go'daki sırada araya giren bir iptal, kart daha çekilmeden iade hesaplıyor |
| D47 | Karta iade yapıldıktan sonra kayıt yazılamazsa rezervasyon "iptal ediliyor" hâlinde kalır ve elle düzeltilir. | Eski hâline dönseydi ikinci iptal karta ikinci kez iade ederdi |
| D48 | Kartın reddedilme kodu, sağlayıcının bildiriminden öğrenildiğinde de saklanır. Go o yolda yalnız açıklamayı saklıyor. | Destek ekibi nedeni aynı yerde bulsun |
| D49 | Bir rezervasyon aynı anda tek değişiklikte yer alır; otelin cevabı beklenirken ikinci değişiklik 409 ile reddedilir. Go izin veriyor. | Go'da misafir iki yeni rezervasyonla kalıyor ya da eskisi hiç iptal edilmiyor |
| D50 | "Bu onaylanınca eskisi iptal edilecek" notu yeni rezervasyonla aynı anda yazılır. Go onu tedarikçi cevap verdikten sonra yazıyor, hemen onaylananda hiç yazmıyor. | Sunucu arada kapanırsa eskisini beş dakikalık kontrol iptal eder; Go'da ikisi de kalır |
| D51 | Kontrol eski rezervasyonu iptal edemezse operasyona kayıt açılır. Go yalnız sunucu günlüğüne yazıyor. | O anda ekranda kimse yok, misafir iki rezervasyonla kalmış olur |
| D52 | Voucher ve proforma PDF'lerini `krilla` kütüphanesi üretiyor; Laravel for Rust'ta PDF yok. Sayfa düzeni, yazı tipi ve metinler Go'dakiyle aynı. | 1.015 belgede her satırın yeri ve metni Go ile karşılaştırıldı |
| D53 | Yazı tipinde olmayan bir işaret (emoji gibi) boş kutu olarak basılır. Go'da otel notunda tek bir emoji varsa voucher hiç açılmıyor (500). | Misafir otele kâğıtsız gitmesin |
| D54 | Voucher'da ve teklif PDF'inde tarayıcıya faturadaki başlık gönderilir (`Cache-Control: private, no-store`). Go orada yalnız `no-store` diyor. | İkisi de saklanmaması için; bir fark yaratmaz |
| D55 | Proformada sayfa sonuna denk gelen satırın tutarı metniyle birlikte sonraki sayfaya geçer; sıfır iade "-0.00" değil "0.00" yazılır. | Go'da tutar ayrı bir sayfada tek başına kalıyor |
| D56 | Değişiklikte tedarikçinin cevabı gecikir, sonra yeni rezervasyon onaylanır da eskisi o arada iptal edilmişse ya da iptal edilemiyorsa, acenteye "rezervasyon onaylandı" e-postası gider. Go bu durumda hiçbir şey göndermiyor. | Acente yeni rezervasyonunun kesinleştiğini öğrensin |
| D57 | Türkçe e-postalarda toplam satırının adı "Toplam". Go e-postada "Tutar", voucher ve proformada "Toplam" yazıyor. | Aynı sayı her yerde aynı adla geçsin |
| D58 | Kredi uyarısında da aynı adrese tek e-posta gider ve adresin başındaki, sonundaki boşluk silinir. Go bunu yalnız rezervasyon e-postalarında yapıyor. | Acentenin adresi yöneticisininkiyle aynıysa uyarı iki kez gitmesin |
| D59 | Cari dökümü (CSV/Excel) bütün hareketleri içerir. Go yalnız en yeni 500 hareketi yazıyor ve bunu söylemiyor. | Muhasebeci eksik dosyayı tam sanmasın |
| D60 | 20.000 satırı geçen dosya verilmez, "daha kısa bir dönem seçin" denir. Go ilk 20.000 satırı verip susuyor. | Aynı neden |
| D61 | Dönem özetinin toplamlarını veritabanı alır, bu yüzden özet hiç kesilmez. Go en fazla 20.000 rezervasyonu belleğe alıp topluyor, fazlası varsa ekranda uyarıyor. | Hem rakam eksik kalmasın hem bellek harcanmasın |
| D62 | Rapor dosyaları tarayıcıda ve ara sunucularda saklanmaz (`Cache-Control: private, no-store`). | İçinde misafir adları ve tutarlar var |
| D63 | Raporda tarih yerine yalnız boşluk yazılırsa tarih verilmemiş sayılır. Go bunu reddediyor. | Laravel'in davranışı; kendi ekranlarımız böyle istek göndermiyor |
| D64 | API müşterisi bir rezervasyonunu değiştirmiş ve otelin yeni rezervasyonu onaylamasını bekliyorsa, bağlı acente o yeni rezervasyonu değiştiremez (409). Go izin veriyor. | Go'da misafir iki rezervasyonla kalabiliyor; D49 ile aynı kural |
| D65 | Rezervasyon dökümünde 20.000 satır sınırı acentenin kendi rezervasyonları ile API müşterisininkileri birlikte sayar; aşılırsa dosya verilmez. | D60 ile aynı neden: eksik dosya tam görünmesin |
| D66 | Tek bir oda iptal edilirken rezervasyonun tamamı o sırada iptal edilirse ya da iptal edilecek bir şey kalmamışsa nedeni söylenir (409). Go "sunucu hatası" (500) veriyor. | Hata bizde değil, istekte |
| D67 | Teklife zaten içinde olan bir fiyat yeniden eklenirse ikinci satır açılmaz, acentenin koyduğu fiyat da değişmez. Go'nun niyeti de bu, ama kontrolü hiç tutmuyor ve satır iki kez ekleniyor. | Müşteri aynı odayı iki kez görmesin |
| D68 | Teklifte otel fotoğrafları aynı anda indirilir (hepsi için en fazla 15 saniye) ve kâğıda sığacak boyuta küçültülür. Go tek tek, her biri için 5 saniye bekliyor ve özgün boyutu koyuyor. | Çok otelli teklif dakikalarca beklemesin, e-postaya sığsın |
| D69 | Teklifte uzun ad ve adresler alt satıra geçer; metni sonraki sayfaya taşan odanın fiyatı ilk satırında kalır. Go'da uzun ad kâğıttan taşıyor, fiyat sonraki sayfada boşlukta duruyor. | Müşteriye giden kâğıt okunur olsun |
| D70 | Teklif listesinde aranan metindeki `%` ve `_` düz karakter sayılır. | D39 ile aynı neden |
| D71 | Bir satır değişince cevapta teklifin yeni değişiklik saati döner. Go eskisini döndürüyor. | Ekran ile kayıt aynı şeyi söylesin |
| D72 | Anlaşmazlıkta istenen tutar yarım kuruştan azsa reddedilir (400). Go bunu 0,00 olarak saklıyor. | D32 ile aynı neden |
| D73 | Bir rezervasyonda aynı anda tek açık anlaşmazlık olur ve kapanan kayda yazılamaz; bu kurallar iki kişi aynı anda denese de tutar. | Go'da iki kişi aynı anlaşmazlığı iki kez açabiliyor |
| D74 | Anlaşmazlığa eklenen resmin gerçekten açılabilmesi gerekir; 8 MB'ı aşan istek 413 alır; dosyalar tarayıcıda ve ara sunucularda saklanmaz. | Ekibe bozuk dosya gitmesin; içinde misafir bilgisi olabilir |
| D75 | Salesforce'un kabul ettiğinden uzun bir yorum parçalara bölünerek gönderilir. Go'da böyle bir yorum hiç gidemiyor ve arkasındaki yorumları da bekletiyor. | Ekip acentenin yazdığının tamamını görsün |
| D76 | Destek asistanı bir bilgiye ulaşamazsa modele yalnız "şu an ulaşılamıyor" denir. Go "sunucu günlüğüne bakın" diyen iç mesajı veriyor. | İç ayrıntı acenteye yansımasın |
| D77 | Acente sitesinde `/support/...` altındaki sayfalar yenilenince de açılır. Go'da bilet sayfası yenilenince "bulunamadı" (404) çıkıyor. | Sayfa adresi kaydedilebilsin |
| D78 | Portalda bir değişiklik yalnız portalın kendi sayfasından ya da anahtarlı bir programdan yapılabilir. Go başka bir alt alan adımızdaki sayfadan gelen isteği de kabul eder. | Çalışanın açık oturumu başka bir sayfadan kullanılamasın |
| D79 | Portalda faturanın tutarı yarım kuruştan azsa reddedilir, 11 MB'ı aşan form 413 alır, listede aranan `%` ve `_` düz karakter sayılır. | D32, D74 ve D39 ile aynı nedenler |
| D80 | Fatura e-postası, o fatura gönderilmeden silinir ya da yenisiyle değişirse gitmez; yenisinin kendi e-postası gider. | Acenteye geçersiz fatura gitmesin |
| D81 | Fatura e-postasında boş adres alıcı sayılmaz. Go boş adresi kaydetmiyor, ama veritabanına başka yoldan girmiş bir boş adrese de göndermeye çalışıyor. | Sağlayıcı bu yüzden e-postanın tamamını reddedebilir |
| D82 | API müşterisinin limiti eksi olamaz; ödemesi yarım kuruştan az olamaz. İkisinde de hangi alanın yanlış olduğu söylenir (400). Go "sunucu hatası" (500) veriyor. | Hata bizde değil, istekte |
| D83 | Başka kurumun müşterisinin ödemeleri istenirse "böyle bir müşteri yok" (404) denir. Go boş bir liste döndürüyor. | Öteki müşteri sayfaları da böyle davranıyor |
| D84 | Müşterinin açılış ve değişiklik saatleri öteki saatlerle aynı biçimde yazılır (`2026-12-25T10:00:00Z`). Go burada `+00` ile biten eksik bir biçim kullanıyor. | Bazı programlar eksik biçimi okuyamıyor; saat aynı |
| D85 | Tedarikçi kuralları aynı anda iki kez okunmaz. | Yavaş kalan eski okuma, yeni kuralın üstüne yazmasın |
| D86 | Tedarikçinin giriş bilgisinde metin olmayan bir değer varsa hemen reddedilir. Go bunu kaydediyor, sonra bir daha okuyamıyor. | Bozuk kayıt hiç oluşmasın |
| D87 | Tedarikçi hesaplarının listesinde bağlantı durumu boş gelir. | Bağlantı burada kurulmuyor (S39) |
| D88 | Kapalı bir tedarikçi profiline eksik giriş bilgisi yazılabilir. Açık bir profilde, tedarikçi de açıksa, bilgilerin tam olması gerekir. | Hazırlık yapılabilsin, canlıda eksik bilgi kalmasın |
| D89 | Kodu olmayan açık bir tedarikçinin profili açılamaz, nedeni söylenir (409). Go "sunucu hatası" (500) veriyor; aynı tedarikçinin hesap listesi de Go'da 500, burada açılıyor. | Hata bizde değil, eksik kayıtta |
| D90 | Artık geçerli olmayan bir rezervasyon satırı değiştirilmek istenirse nedeni söylenir (409). Go 500 veriyor. | Aynı neden |
| D91 | Satıra otel numarası yazılırken satırın o rezervasyona ait olması gerekir. Go adresteki rezervasyona bakmıyor. | Yanlış bir bağlantı başka misafirin numarasını değiştirmesin |
| D92 | Değiştirilen satırın yerine geçen satır, eskisi kaç oda içinse o kadar oda içindir. Go hep 1 yazıyor. | Üç odalık satır tek odaya düşmesin |
| D93 | Otel numarası, oda kodu, pansiyon ve maliyet sığmayacak kadar uzun ya da büyükse hangi alanın yanlış olduğu söylenir (400). Go 500 veriyor. | Hata bizde değil, istekte |
| D94 | Aynı tedarikçi kodu iki kurumda varsa satır eklenmez, bu söylenir (400). Go 500 veriyor. | Satır yanlış kurumun tedarikçisine yazılmasın |
| D95 | Arka ofiste rezervasyonun yanındaki bilgiler (kim adına yapıldığı, operatör işlemleri, takip durumu) okunamazsa sayfa hata verir. Go onları göstermeden devam ediyor. | Operatör eksik bilgiyi "yok" sanmasın |
| D96 | Portal kullanıcısı olmayan bir kuruma yazılmak istenirse bu söylenir (400). Go 500 veriyor. | Hata bizde değil, istekte |
| D97 | Girişi açık son hesap, iki kişi aynı anda son iki hesabı kapatmaya ya da silmeye çalışsa bile açık kalır. Go'da ikisi birden geçebiliyor. | Portala kimsenin giremediği bir durum oluşmasın |
| D98 | Token'ın geçmişte kalan ya da okunamayan bitiş tarihi için doğru alan söylenir. | Formda doğru kutu işaretlensin |
| D99 | İndirilen oturum metninde büyük sayılar ve iç içe değerler okunduğu gibi yazılır. Go `1.2e+06` ve `map[…]` yazıyor. | Dosyayı insan okuyor |
| D100 | Bir bölgeye eklenen yazılış en çok 256 karakter olabilir. Go 256 bayt sayıyor, yani Arapça bir yazılış yarısında reddediliyor. | Mesaj "256 karakter" diyor |
| D101 | Elle çizilen bölge sınırında yükseklik ve koordinat sistemi bilgisi varsa yok sayılır. Go yükseklik varsa 500 veriyor, birden çok parçalı çizimde koordinat sistemi bilgisi varsa da. | Çizim programları bunları kendiliğinden yazıyor |
| D102 | Token'la arama yapan bir program tedarikçi süzgeci gönderirse süzgeç uygulanır. Go bunu sessizce yok sayıyor, oysa cevapta tedarikçileri aynı programa gösteriyor. | İstenmeyen tedarikçinin fiyatı istenenmiş gibi gelmesin |
| D103 | Eşlemede yanlış yazılmış bir karar (`acept` gibi) reddedilir (400), olmayan bir çift için 404 döner. Go, "accept" dışındaki her sözü kesin ret sayıyor. | Ret kalıcı; bir yazım hatası iki oteli sonsuza dek ayırmasın |
| D104 | Verilen karar değişmez: birleştirilmiş çift sonradan reddedilemez (409), ikinci "kabul" ilk karar verenin adını silmez. Birleştirme ile karar birlikte yazılır. | Birleştirme geri alınamıyor; kayıt gerçekte olanı göstersin |
| D105 | "Hepsini kabul et" yalnız birleşebilecek çiftleri seçer, birleşemeyenleri bir kez sayar ve oteli artık olmayan çifti kuyruktan çıkarır. Go'da en iyi 200 çift birleşemeyenlerden oluşursa iş orada takılıp kalıyor, oteli olmayan çift de "kabul edildi" sayılıyor. | Düğme söylediğini yapsın |
| D106 | Aynı oteli ayırma ya da aynı listeyi işleme isteği aynı anda iki kez gelirse (çift tıklama) biri yapılır, öteki nedenini söyler. | Go geride boş bir otel bırakabiliyor |
| D107 | Oda eşleme çalışması, satır sınırının ortasından kestiği oteli atlar. Go onu odalarının bir kısmına bakarak değerlendiriyor. Kodu olmayan tedarikçinin odaları da çalışmayı durdurmaz (Go 500 veriyor). | Eksik bilgiyle öneri çıkmasın |
| D108 | Yüklenen eşleme listesinde oda, otelinin koduyla birlikte aranır; `link` dışındaki işlem reddedilir; bölge satırları da uygulanır; hatanın hangi satırda olduğu söylenir. Go otel koduna ve işlem sütununa bakmıyor, bölge satırına "tamam" deyip onu atlıyor. | Listeyi yazan kişi ne istediyse o olsun |
| D109 | Excel'in kaydettiği liste olduğu gibi okunur: baştaki görünmez işaret, boş satırlar ve yalnız virgül olan satırlar sorun çıkarmaz. Satır numaraları dosyadakilerdir. | Operatör listeyi Excel'de hazırlıyor |
| D110 | Yalnız enlemi ya da yalnız boylamı olan otelin konumu bilinmiyor sayılır. | Haritada yanlış yerde görünmesin |
| D111 | Eşleme işi sürerken operatör bir çifti reddeder ya da birleştirirse iş buna uyar. Go, saatler önce okuduğu listeyle yine birleştiriyor. | Birleştirme geri alınamıyor; insanın kararı üstün |
| D112 | `--retire`, yeniden bulunamayan önerileri yalnız bu çalışmanın baktığı tedarikçi çiftleri için kuyruktan çıkarır ve otel sayısı sınırıyla birlikte kullanılamaz. Go hiç bakmadığı tedarikçilerin önerilerini de çıkarıyor. | Bakılmayan otel için "artık yok" denemez |
| D113 | Aynı derecede iyi adaylardan numarası küçük olan önce gelir. Go'da hangi 25 adaya bakılacağı veritabanının o anki sırasına kalıyor. | Aynı veride iki çalışma aynı sonucu versin |
| D114 | Öneri kanıtıyla, birleştirme kararıyla birlikte yazılır. "Karşılıklı en iyi olma" şartı ve kanıt yazımı kapatılamaz; Go'da ikisi de ayardan kapanabiliyor. | Yarıda kalan iş eksik kayıt bırakmasın; operatör her öneride nedeni görsün |
| D115 | Eşleme işleri konsol komutu oldu: `match:hotels` ve `match:destinations`. Go'daki `-mode match …` seçeneklerinin yeni adları `--help` ile görülüyor. | Laravel'in komut yapısı; seçenek yanlış yazılırsa iş başlamadan söylüyor |
| D116 | Eskimiş çiftler (oteli artık olmayan ya da iki yanında aynı tedarikçinin oteli bulunan) işin başında kuyruktan çıkar. Go bunu işin sonunda yapıyor. | İş saatlerce sürerken operatör boşuna onlara bakmasın |
| D117 | "Şu işaret yoksa birleştirme" seçeneğini (`-match-auto-apply-require`) almadım; yerine yalnız seçilen türleri birleştiren `--classes` var. | İki seçenek aynı işi görüyordu, Go'da da ikincisi kullanılıyor |
| D118 | Oda işi (`match:rooms`), sıradaki bin otelin hiçbirinde oda yoksa bir sonraki bine geçer. Go o noktada işi bitmiş sayıyor ve kalan otellere bakmıyor. | Odası gelmemiş oteller ötekileri engellemesin |
| D119 | `--no-merge` ile başlatılan oda işi, bir tedarikçinin aynı odayı birkaç kez listelediği yerlere de dokunmaz. | "Birleştirme" denince hiçbir oda birleşmesin |
| D120 | Oda işinin deneme dosyası (`--dry-run`), tek tedarikçinin kendi içinde birleşecek odaları da tek tek yazar. Go bunların yalnız sayısını veriyor. | Geri alınamayan bir işten önce ne olacağı görülebilsin |
| D121 | Kuyrukta bekleyen otel çiftlerinin gerekçesini yeniden yazan iş ayrı bir komut oldu: `match:annotate`. Puana ve karara dokunmaz. Go'da eşleme komutunun bir seçeneğiydi. | Birleştiren işle karışmasın |
| D122 | İş listesinde yalnız hiçbir şey yazmayan çalışma "deneme" diye görünür. Go, birleştirme kapalıyken kuyruğa öneri yazan çalışmaya da "deneme" diyor. | Kuyruğu dolduran bir iş deneme sanılmasın |
| D123 | İş listesindeki "yeniden başlat" komutu iki servisin işlerinde de tek bir ayardaki imajı (`RUN_RERUN_IMAGE`) gösterir. İki servis birlikte çalıştığı sürece bu ayar hangi servisinse, ötekinin işi için komuttaki imaj adı elle değiştirilmeli. | Go'nun ayarıyla aynı; geçiş bitince sorun kalmıyor |
| D124 | Odaları adından etiketleyen Go işini (`tag-rooms`) almadım. Etiketleri, odayı tedarikçiden çeken yazmalı; o iş de bu projede değil (S14). Motor bu tablodan yalnız odanın kaç kişilik olduğunu okuyor. | Go'daki bu iş elle çalıştırılınca HyperGuest ve iOL odalarının kişi sayısını da siliyor |
| D125 | Sunucu yalnız sayfaların yüklediği dosyaları verir. Go `web/` klasöründe ne varsa veriyor, `README.md` ve `package.json` dahil. | Dışarıya gerekmeyen bir şey çıkmasın |
| D126 | Portalda olmayan bir adres yazılınca sade bir "bulunamadı" sayfası çıkar. Go JSON gösteriyor. Sayfaların kendi çağırdığı adreslerde cevap Go'daki gibi JSON. | Adresi yanlış yazan bir insan |
| D127 | Portalın giriş sayfası da başka siteye götüren bağlantıyı temizler. Go'da bu açık duruyor (S38). | Güvenlik |
| D128 | Geliştirici sayfasından inen dosyalar "yalnız bu kişi için, her seferinde sor" diye işaretlenir. | Cloudflare `.zip` dosyalarını aksi söylenmedikçe herkes için saklıyor; giriş yapmamış birine de verebilirdi |
| D129 | gRPC tanımlarının paketinde dosyalar kendi klasörleriyle durur (`abeds/v1/…`). Go hepsini tek klasöre koyuyor. | Dosyalar birbirini bu yolla çağırıyor; partner paketi açınca elle düzeltmeden derleyebilsin |
| D130 | Anahtar sayfasındaki örnek istekte adres, `PUBLIC_BASE_URL` boşsa sayfanın kendi adresidir. Go sabit bir adres yazıyor. | Deneme ortamında canlının adresi görünmesin |
| D131 | Ölçüm sayfasını (`/metrics`) bir programın token'ı da okuyabilir, sayfada programın belleği de var. Oda iptali sayacını almadım, aynı bilgi veritabanında duruyor. | Ölçüm toplayan bir araç portala giriş yapamaz; bellek bu projenin asıl nedeni |
| D132 | Laravel'in örnek adresi `/api/version` kaldırıldı. | Herkese hangi sürümü kullandığımızı söylüyordu |
| D133 | Tedarikçiyle çözülecek işlerin Case'lerinde tedarikçinin adı portalda yazdığı gibidir. Go'da birkaç tedarikçinin adı kodun içinde sabit. | Yeni bir tedarikçi eklenince ya da adı değişince kod değişmesin |
| D134 | Cevabı gelmeyen rezervasyonda, tedarikçide aranacak adı o tedarikçinin bağlantısı söyler. Go bunu her tedarikçi için ayrı ayrı hesaplıyor ve yanına tedarikçinin alan adını da yazıyor; biz yalnız değeri yazıyoruz. | Tedarikçiye özel kurallar bu projede durmasın (S14) |
| D135 | Case'ler teker teker alınır ve gönderilir, bu iş her dakika çalışır. Go 25'er 25'er alıyor. | Sunucu yarıda kapanırsa yalnız bir kayıt on dakika bekler |
| D136 | Yarım kalan bir Case, acentelerin anlaşmazlık ve biletlerinde de son 90 günde aranır. Go bunlarda 30 güne bakıyor. | Bütün Case'ler aynı kodla açılıyor |
| D137 | Fotoğraf, bina ve harita işlerinin "deneme" çalışması yok. Go'da sonucu dosyaya yazan bir seçenek var. | Bu işler hiçbir oteli değiştirmiyor, yalnız eşlemenin okuduğu tabloları dolduruyor. Yarıda kesilen iş kaldığı yerden devam eder |
| D138 | Otelin hangi binada durduğunu veritabanının harita eklentisi (PostGIS) hesaplar, Go bunu kendi koduyla yapıyor. Uzaklıklar en çok 10 cm farklı çıkıyor. | Daha az kod; 1.676 otelin hepsinde bulunan bina aynı |
| D139 | Açık haritanın yeni bir dosyası yüklenince otellere yeniden bakılır. Go'da bunun için ayrıca bir seçenek vermek gerekiyor, verilmezse yeni yerler bir yıl görülmüyor. | Dosyayı yükleyen bunun için yüklüyor |
| D140 | Bir kez indirilemeyen fotoğraf `--again` denince yeniden denenir. Go onu bir daha hiç istemiyor. | Geçici bir hata otelin fotoğrafını sonsuza kadar elemesin |
| D141 | Bu işlerdeki `--limit` yalnız yeni bakılan otelleri sayar. Go baştan o kadar oteli alıyor, bu yüzden ikinci çalıştırma hep aynı otellere takılıyor. | Uzun bir iş parça parça bitirilebilsin |
| D142 | Fotoğrafın ikinci numarası (`phash`) yazılmaz. | Onu okuyan hiçbir şey yok, hesabı ise zaman alıyor |
| D143 | Otel listesini eşleştiren iş haritadaki yerleri `evidence:import-places` ile yüklenen tablodan okur ve bir yerin bütün adlarına bakar. Go bunun için ayrı bir dosya istiyor ve yalnız ana ada bakıyor. | Aynı harita dosyası iki kez indirilmesin |
| D144 | Yapay zekâya sorulan seçenekler bizim otel numaramızla yazılır, Go'daki gibi c1, c2 diye değil. | İş yeniden çalışınca sıra değişebilir; eski bir cevap başka bir oteli göstermesin |
| D145 | Cevabı gelmiş ya da tedarikçi koduyla kesinleşmiş otel yeniden sorulmaz, yeni soru dosyası eski cevabın üstüne yazılmaz. | Her soru para ve zaman; Go hepsini baştan soruyor |
| D146 | Webden gelen onay, bulunan telefon bizdekiyle aynıysa 96, değilse 92 puan alır. Hangi otel hakkında olduğu yazmayan cevap kullanılmaz. Go telefon yazan her onaya 96 veriyor. | Başka bir numara otelin kanıtı değil |
| D147 | Yanlış yazılmış bir cevap dosyası işi durdurur ve hangi dosya olduğunu söyler. Go böyle cevapları sessizce atlıyor. | Kaybolan bir cevabı kimse fark etmez |
| D148 | Adı olmayan otelimiz seçenek olarak sunulmaz, yalnız tedarikçi koduyla bulunabilir. | Adsız bir otelin aynı otel olduğunu kimse söyleyemez |
| D149 | Canlı ayarlarla çalışan sunucu, portal sayfalarını yalnız `APP_URL` adresinde ve onun altındaki adreslerde açar; başka bir host adıyla gelene 400 der. Partner API ve sağlık adresi her host adında cevap verir. Go portalı her host adında açıyor. | Uydurma bir host adı, bağlantıları başka siteye çevirmesin; Laravel'in kendi kuralı |
| D150 | Sonraki sayfası için bellekte tutulan aramalar, sayılarının yanında toplam teklif sayısıyla da sınırlı: portalda 500.000, acentelerde 500.000 teklif (yaklaşık 600'er MB, ayarı `SEARCH_KEPT_OFFERS`). Dolunca en eski arama süresinden önce silinir. Süresi dolanlar yarım dakika içinde bırakılır. Go yalnız arama sayısına bakıyor (64, 300, 128) ve portalınkileri sonraki arama gelene kadar tutuyor. | Büyük bir şehrin araması küçük bir yerinkinden yüz kat fazla yer tutuyor; sayı tek başına belleği sınırlamıyor |
| D151 | Kart sağlayıcısı cevap vermeden ödemeden vazgeçilirse, sonradan gelen bloke hemen kaldırılır. Go bu blokeyi kapanmış ödemeye yazıyor ve ona bir daha kimse bakmıyor. | Müşterinin kartı günlerce boşuna bloke kalmasın |
| D152 | Bir cevap en çok bir dakika bekletilir. Tedarikçiye ya da kart sağlayıcısına sorulan işlerde bu 2 ile 4 dakika, eşleme listesi yüklerken ve toplu birleştirmede 5 dakikadır. Go her cevabı bir dakikada kesiyor, iş arkada sürüyor. | Bin satırlık bir listenin sonucunu operatör görebilsin |
| D153 | Aynı ödemede ikinci bir kart girilirse, onun blokesini kaldıran istek ayrı bir numarayla gider. Go iki kart için aynı numarayı kullanıyor. | Checkout.com tanıdığı bir numaraya 72 saat boyunca eski cevabını veriyor; ikinci kart bloke kalabilirdi |
| D154 | Okunmadan reddedilen bir isteğin gövdesinin kalanı, cevap gitmeden önce 30 saniyeye kadar okunup atılır; bitmezse cevap bağlantının kapanacağını söyler. Go 256 KB'a kadar okuyor, fazlasında bağlantıyı yarım saniye sonra kapatıyor. | Yoksa Traefik'in o bağlantıdan gönderdiği sıradaki istek 502 alıyor; yarım saniye bekletmeye framework izin vermiyor |
| D155 | İstemcisi vazgeçen bir isteğin veritabanındaki sorgusu en geç üç saniyede durur. Go hemen durduruyor. | Framework yalnız bağlantıyı kapatıyor; ayar olmadan sorgu 15 saniyeye kadar kimse için çalışıyordu |
| D156 | Cevabını hiç okumadan bekleyen bir istemcinin bağlantısını kapatan bir süre yok. Go bunu bir dakikada kapatıyor. | Framework'te ayarı yok. Yalnız çok büyük cevapta ve donmuş bir istemcide olur; bağlantı koptuğunda bellek geri gelir |
| D157 | `migrate:fresh` komutu her yerde reddedilir. Framework'ünki `own_portal` ile birlikte `public` şemasındaki, yani başka projelere ait bütün tabloları da siler ve yalnız `APP_ENV` canlıyı gösterdiğinde sorar. | Canlı veritabanını gösteren bir ayar dosyasıyla yanlışlıkla çalıştırılması yeterdi |
| D158 | Go'nun veritabanını devralan işaretleme, uygulamanın kendi komutu: `baseline:adopt`. Go'nun kayıtları beklenenden bir dosya bile farklıysa reddeder ve hiçbir şeyi değiştirmez. | İlk `migrate`'ten önce bir kez çalışması gerekiyor; şimdiye kadar yalnız deneme programındaydı |
| D159 | Görseller Go'dakinden dört yerde farklı sunuluyor: AVIF ve HEIC kendi türüyle gidiyor (Go "bilinmeyen dosya" diyor), indirilirken belleğe değil doğrudan diske yazılıyor, yanlış bir ayar sunucuyu başlatmıyor (Go günlüğe yazıp görselleri kapatıyor) ve her görselin sürüm etiketi (ETag) burada başka. | 15 MB'a kadar olan dosyalar bellekte toplanmasın; yanlış ayar sessizce geçmesin. Etiket yüzünden tarayıcılar her görseli geçişten sonra bir kez yeniden indirir |
| D160 | Arayanın adresi yalnız Cloudflare'in ve kendi ağımızın bildirdiğinden okunuyor; yanlış parolalar IPv6'da adrese değil ağa (/64) sayılıyor; `X-Forwarded-Host` başlığı isteğin asıl adresinden farklıysa istek reddediliyor (partner API'de değil). Go herkesin yazdığı adrese inanıyor, o başlığa ise hiç bakmıyor. | Parola deneyen biri her denemede başka adres yazamasın; bir sitenin sayfası başka bir sitenin adresinde görünmesin |
| D161 | Otel eşleme işi, bekleyen kuyruktan bir birleşme yaptığında da ikinci tura geçiyor. Go yalnız tarama birleştirdiyse geçiyor (G111). | Aynı oteli üç tedarikçi satıyorsa üçü tek işte birleşsin, biri sonraki işe kalmasın |
