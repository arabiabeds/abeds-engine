# abeds-engine yol haritası

Tarih: 27 Aralık 2026. Durum: **Taşınacak kodun tamamı yazıldı: arama, rezervasyon, partner API, retail, portal ve eşleme işleri.** Go'da bilerek kalan tek parça, eşlemenin doğruluğunu ölçen araç (S50). Faz 0 ve 1 bitti. Faz 2 (tedarikçiler) bu projeden çıktı, ayrı kütüphanede kalıyor. Faz 3, 4, 5, 6 ve 7 yazıldı ve Go'dan alınan kayıtlarla karşılaştırıldı. Hiçbiri henüz müşteriye hizmet vermiyor. Canlıya geçiş için kalanlar: tedarikçilere bağlanacak servis (S14), `own_portal` yedeği (S3), kodun GitHub'a gönderilmesi (S1), programın nerede derleneceği (S51) ve senin inceleyeceğin kararlar. Kurulum ve neyin denendiği [`DEPLOY.md`](DEPLOY.md) dosyasında, bellek sonucu bölüm 2'de. K1–K4 kararlaştırıldı, K5–K8 açık.

Bu belge, bugünkü Go sisteminin (booking-engine) Laravel for Rust ile yeniden yazılmasını planlar. Tedarikçi entegrasyonları (supplier-integrations-library) kapsam dışıdır; ayrı kalır.

## 1. Kısa sonuç

- **Laravel for Rust, PHP ile Rust'ın birleşimi değil.** Axum ve Tokio üzerine kurulu, tamamen Rust bir framework. Tek binary üretir. "Neyi Laravel'e, neyi Rust'a koyalım" sorusu yok; asıl soru sistemin ne kadarının framework'e bağlanacağı.
- **Karar: her yerde Laravel for Rust.** Tek proje, tek dil, tek program. Tek istisna partnerlere açık API (v1 ve gRPC); onlar aynı programın içinde kendi Rust kodumuzla yazılır. Arama, fiyat, eşleme ve tedarikçi kuralları Laravel'i tanımayan ayrı klasörlerde durur; veritabanına ise Laravel ile ulaşılır.
- **En büyük amaç bellek:** servis büyüdükçe sorun olmasın. İkincisi Laravel'in özellikleri. **Ölçtük: yeni veri düzeniyle birlikte Rust, tutulan arama başına belleği yaklaşık 3,5 kat azaltıyor** (bölüm 2).
- **Framework çok yeni.** İlk sürümü 29 Kasım 2026'da çıktı, bugün 0.5.0'da ve kendi dokümanı 1.0'dan önce kırıcı değişiklik olabileceğini söylüyor. 0.2 ile 0.5 arasında 13 kırıcı değişiklik saydım.
- **Aynı veritabanı devralınır, geçiş müşteri müşteri yapılır.** Go sistemi son faza kadar çalışır durumda kalır ve her müşteri geçişinin geri dönüşü vardır.
- **Şu an geçiş için uygun bir dönem.** Raporlara göre partner trafiği günde 100 aramanın altında ve tek API müşterisi var. Aynı sebeple canlı trafik tek başına kanıt olmaz; kanıtı kayıtlı ve üretilmiş senaryolarla kuracağız.

Go'daki geliştirme durmuyor; Rust tarafı değişiklikleri takip ediyor (bölüm 6). Canlı veritabanına bu projeden hiç bağlanılmıyor; testler yerel verinin bu projeye ait kopyasında yapılıyor.

## 2. Bilmen gereken itiraz

Ana kaynak olarak verdiğin belge ("iş mantığı ve teknik spesifikasyon", bölüm 17) bu servis için Laravel for Rust'ı **önermiyor**, düz Axum + tonic öneriyor. Rust'a geçişin iş gerekçesini de zayıf buluyor. İtirazlarını framework'ün 0.5.0 kaynak koduna bakarak tek tek kontrol ettim:

| İtiraz | Bugün geçerli mi? | Planda karşılığı |
| --- | --- | --- |
| Beta, kırıcı değişiklik riski | Evet | İş kuralları framework'ü tanımaz, SQL'ler bizde kalır; sürüm sabitlenir |
| gRPC desteği yok | Evet | gRPC, aynı süreçte ayrı portta tonic ile çalışır |
| Migration modeli bizimkiyle uyuşmuyor | Evet, ama değiştirmek istiyoruz | Bugünkü şema başlangıç noktası olur, sonrası Laravel migration'ı |
| Otomatik doğrulama v1 hata biçimini bozar | Evet | v1, framework'ün dışında kalır |
| Ham Axum'a inme yolu belirsiz | Hayır, yolu var | v1 ayrı bir Axum router'ı olarak yazılır |
| Hazır parçalarının hiçbiri kullanılmıyor | Kısmen | Kabukta kullanılacaklar bölüm 3'te |
| Rust kullanıcı gecikmesini değiştirmez | Büyük olasılıkla evet | Kullanıcının beklediği sürenin çoğu tedarikçi; kazanç bellek ve işlemcide |

Bu yapının sağladığı güvence şu: Faz 0'da framework beklentiyi karşılamazsa ekranlar ve veritabanı katmanı değişir; arama, fiyat, eşleme ve tedarikçi kodu aynen kullanılır.

### Bellek ölçümünün sonucu (23 Aralık 2026)

**Belleği asıl şişiren, aramanın kendisi değil, aramadan sonra bellekte tutulanlar.** Bugünkü Go servisi portaldaki her aramayı 10 dakika, her teklifi 15 dakika saklıyor. Aynı teklif üç ayrı biçimde duruyor: ham teklif, hazır sonuç ve teklif kaydı. Trafik arttıkça büyüyen kısım bu.

Yeni düzende her teklif bir kez, küçük bir satır olarak tutuluyor; ekrana gelecek oteller o anda hesaplanıyor. Bunu Rust'ta yazdım. Neyin düzenden, neyin dilden geldiği görülsün diye aynı düzeni Go'nun ayrı bir kopyasında da denedim. Üçü de aynı cevabı veriyor: 40.000 fiyatta sıfır fark.

Linux konteynerinde, 300 otellik ve 12.000 teklifli aramalarla:

| | Bugünkü Go | Yeni düzen, Go | Yeni düzen, Rust |
| --- | --- | --- | --- |
| Bellekte tutulan her portal araması | 51 MB | 15–17 MB | 14 MB |
| 16 portal araması tutulurken toplam | 815 MB | 277–315 MB | 235–245 MB |
| Aynı anda 8 arama çalışırken en yüksek | 500–546 MB | 236–453 MB | 184–450 MB |
| Saniyede biten arama (8 eşzamanlı) | 22 | 19 | 73–100 |

Bellek satırları 24 Aralık'ta, bugünkü Go koduyla yenilendi; hız satırı 23 Aralık'tan. Rust aralığı, bellek ayırıcının seçimine bağlı (sistemin kendisi ve jemalloc); mimalloc ile 16 arama 427 MB tutuyor.

- **Rust ve yeni düzen birlikte, tutulan arama başına belleği yaklaşık 3,5 kat azaltıyor.** (İlk ölçümde 4–5 kattı; Rust artık tekliflerin yanında oda içeriğini de saklıyor, Go da daha az kopyalıyor.) Kazancın büyük kısmı düzenden, kalanı Rust'tan geliyor. Bugünkü yapıyı Rust'a aynen çevirdiğim ilk ölçümde, tutulan sonuçlarda fark yalnız %20 civarındaydı.
- **İşlemci kazancı dilden geliyor:** Rust aynı sürede 3–4 kat fazla arama bitiriyor. Tedarikçi beklemesi bu hesaba dahil değil.
- **Kalan 14 MB'ın yaklaşık 7'si tedarikçinin şifreli verisi.** Bu ancak teklifler süreç dışındaki bir depoya alınırsa küçülür (K6).
- **Bellek ayırıcı seçimi önemli.** Laravel'in hazır gelen ayarı (mimalloc) ölçümlerin hepsinde en çok ya da en çoğa yakın yer tutuyor. Uzun denemede büyümeyen ve yük geçince belleği geri veren tek seçenek jemalloc oldu; program artık onu kullanıyor (`docs/SORULAR.md`, S21).
- **Sınırları:** veri üretilmiş, gerçek trafik değil. En uzun deneme 35 dakikada 46.600 arama; haftalarca çalışan bir servis ölçülmedi. Go ile yan yana 14 dakikalık denemede, yalnız partner aramalarıyla, Go en çok 423 MB, Rust en çok 182 MB tuttu; ikisi de büyümedi. Veritabanı ve tedarikçi beklemesi yok.

**Go'da bugün de bir sınır var:** teklif kaydı en fazla 200.000 teklif tutuyor. 12.000 teklifli aramalarda bu, 15 dakika içinde yaklaşık 16 arama demek. Dolunca süresi bitmemiş teklifler siliniyor ve müşteri o teklifi seçerse "teklif artık yok" cevabı alıyor.

Ayrıntısı ve tekrar çalıştırma yolu: [`parity/search-memory`](../parity/search-memory/README.md).

## 3. Mimari

Tek süreç, üç kapı:

| Kapı | Ne sunar | Neyle yazılır |
| --- | --- | --- |
| Web | Portal, yönetim, back-office, retail, oturum günlüğü, `/dev` | Laravel for Rust |
| Sözleşme | `/client/v1`, eski `/api/v1` yolları, canlı arama akışı | Axum, framework'süz |
| gRPC | `abeds.v1` | tonic, framework'süz |

İlk ikisi bugünkü gibi aynı adreste ve aynı kapıdadır, ayrı kapısı olan yalnız gRPC'dir (S45). Üçü de aynı çekirdek paketleri çağırır; paketlerin listesi ve sınırları [`crates/README.md`](../crates/README.md) dosyasında. Laravel uygulaması repo kökünde durur, böylece `laravel` komutları standart düzende çalışır.

### Laravel'den ne kullanıyoruz

| Parça | Karar | Neden |
| --- | --- | --- |
| Uygulama yaşam döngüsü, ayarlar, servis kabı | Kullan | Kabuğun temeli |
| Host'a göre yönlendirme | Kullan | Portal, retail ve log host'ları bugün de böyle ayrılıyor |
| Komutlar | Kullan | Bugünkü `-mode` işleri |
| Süreç içi periyodik işler | Kullan | Kur, erişim kuralı ve vergi etiketi yenileme, webhook gönderimi, yarım kalan işlerin takibi |
| Canlı akış (SSE) | Retail'de kullan | Framework sona kendi kapanış olayını ekliyor; onu kapattım |
| E-posta ve çeviri | Kullan | Mailgun için gönderici biz yazarız, hazır gelmiyor |
| Kuyruk | Acente e-postalarında kullan | Şimdilik aynı süreçte çalışıyor; kalıcı kuyruk S35 |
| Zamanlayıcı, workflow | Sonra değerlendir | Bildirim ve takip satırları rezervasyonla aynı transaction'da yazılıyor; bunu bozmamalı |
| Veritabanı katmanı | Her yerde kullan, para ve aramada düz SQL ile | Mevcut SQL ölçülmüş ve test edilmiş; ORM'e çevirmeden Laravel üzerinden çalıştırılır |
| Doğrulama ve hazır giriş sistemi | v1'de ve partner girişinde kullanma | Cevap biçimi ve kimlik şeması dondurulmuş |
| Migration | Kullan | Her dosya bir kez çalışır ve kaydedilir; ayrıntısı aşağıda |

### Bulduğum on bir tuzak

1. **Yazmayı kendiliğinden tekrarlıyor.** 0.5.0'dan beri bağlantı koparsa sorgu bir kez daha çalıştırılıyor ve buna yazmalar dahil. Framework'ün kendi dokümanı yazmanın iki kez uygulanabileceğini söylüyor. Transaction içinde bu olmuyor. Bugünkü Go sistemi hiç tekrarlamadığı için transaction'sız para yazımları orada güvenli; örneğin müşteri ödemesi ve acente defterine elle eklenen ödeme. Denedim: cevabı kaybolan tek bir yazma, transaction dışında iki satır yazdı ve "başarılı" döndü; transaction içinde hata döndü ve hiç satır yazmadı. Yeni sistemde para yazan her fonksiyon transaction ister, transaction'sız çağrılırsa derlenmez.
2. **`migrate:fresh` komutu bağlandığı şemalardaki bütün tabloları siler.** Bizim ayarımızda bunlar `own_portal` ve `public`; ikincisinde başka projelerin tabloları duruyor. Framework yalnız `APP_ENV` canlıyı gösterdiğinde soruyor. Yani `.env` dosyası canlı veritabanını gösteren bir geliştirici bilgisayarında hiç sormadan silerdi. Komutu kapattım, artık her yerde reddediyor. Uygulama yine de tablo silme yetkisi olmayan bir veritabanı kullanıcısıyla çalışmalı.
3. **Gelen veriyi değiştiriyor.** Baştaki ve sondaki boşlukları siliyor, boş metni `null` yapıyor. v1'de bu, sözleşmeyi sessizce değiştirir. v1'in framework dışında kalmasının bir nedeni de bu.
4. **Ondalık sayıları tam doğru okumuyor.** Rust'ın yaygın JSON kütüphanesi varsayılan ayarda bir sayının son hanesini kaydırabiliyor. Karşılaştırma sırasında ortaya çıktı; doğru okuma ayarı açıldı ve fark sıfıra indi.
5. **Aynı anda iki deploy, aynı migration'ı iki kez çalıştırabiliyor.** Framework kilit almıyor. Denedim: müşteri limitini 1 artıran bir migration iki kez işledi. Kayıt tablosunda migration adını tekil yaptım; artık geç kalan deploy geri alınıyor. Bu, transaction dışında çalışan özel migration'ları korumaz; onlar tekrar çalışmaya dayanıklı yazılır.
6. **PgBouncer arkasında varsayılan ayar hata veriyor.** Framework sorguları bağlantıda hazır tutuyor, PgBouncer ise bağlantıyı değiştiriyor. Denemede işlemlerin üçte birine varan kısmı hata aldı, bazı koşularda ise hiç hata çıkmadı; yani kısa bir test bunu gözden kaçırabilir. Tek ayarla kapanıyor (`statement_cache_capacity=0`) ve kapalıyken hata olmadı.
7. **Kapanış süresi dolunca gRPC bağlantısı cevapsız kesiliyor.** Laravel kendi isteklerine 503 döner. v1 de artık onun kapısından geçtiği için aynı cevabı alır, ayrı kapısı olan gRPC almaz.
8. **Eşleme puanı işlemciye göre değişebiliyor, bugün Go'da da.** Go, ARM işlemcide (Apple bilgisayarlar dahil) bazı işlemleri birleştirip son haneleri farklı hesaplıyor; Go'nun kendi eşleme testi bu yüzden Mac'te kalıyor. Denenen örneklerde hiçbir puan karar eşiğini geçmedi. Rust sürümü bu birleştirmeyi yapmıyor ve Go'nun amd64 sonucunu veriyor. Rust'ı amd64 işlemcide henüz çalıştırmadık; GitHub'daki denetimler amd64'te çalışıyor ve bu testi de içeriyor, yani ilk push bunu kendiliğinden dener. Eşleme kodunda `mul_add` kullanılmaz.
9. **Okunmadan reddedilen bir istek başkasının isteğini düşürüyor.** Framework'ün altındaki HTTP kütüphanesi, gövdesi sonuna kadar okunmamış bir isteğin bağlantısını haber vermeden kapatıyor. Öndeki Traefik herkesin isteğini aynı birkaç bağlantıdan gönderdiği için sıradaki istek, yani başka bir partnerin araması, 502 alabiliyor. Denedim: yanlış anahtarla uzun gövdeler gelirken düzgün isteklerin yaklaşık yüzde 4'ü böyle düştü. Go gövdenin kalanını okuyup atıyor; artık biz de öyle yapıyoruz ve aynı denemede 27.000 istekte tek hata olmadı. Aynı nedenle boş bir bağlantı 120 saniye açık tutuluyor: framework'ün varsayılanı 75, Traefik'inki 90 saniye.
10. **Açık bağlantı sınırını kimse yükseltmiyor.** Her program düşük bir sınırla başlar; yeni Docker kurulu birçok sunucuda bu 1.024 açık dosya ve bağlantıdır. Go bunu kendiliğinden en üste çıkarıyor, framework çıkarmıyor. Yoğun saatte her arama bütün tedarikçilere aynı anda bağlandığı için sınır dolar ve yeni bağlantı açılamazdı. Sunucu artık açılırken bunu kendisi yapıyor.
11. **Vazgeçen istemcinin sorgusu çalışmaya devam ediyor.** Partner bağlantıyı kapattığında framework işi bırakıyor, ama veritabanına haber vermiyor. Denedim: sorgu 15 saniyelik sınıra kadar sürüyor ve bizim 25 bağlantımızın dışında sayılıyor. Veritabanı yavaşladığında istemciler vazgeçip yeniden sorar; yığılma, veritabanını paylaşan bütün projeleri etkilerdi. Veritabanı artık her saniye karşı tarafın durup durmadığına bakıyor ve sorgu en geç üç saniyede bitiyor.

### Migration düzeni

Bugün Go her açılışta 111 dosyayı kontrol ediyor. Değişmeyen dosyalar 1 Kasım'dan beri atlanıyor, ama bir dosya çalışırsa ondan sonrakilerin hepsi de yeniden çalışıyor. Yeni düzen:

1. **Başlangıç noktası:** 111 dosyanın sonucu tek bir şema dosyası olur, eski dosyalar taşınmaz. Dosyaların eklediği başlangıç verisi (tedarikçiler, vergi türleri gibi) ayrıca taşınır.
2. **Sonrası:** her değişiklik yeni bir dosyadır. Bir kez çalışır, kaydedilir, bir daha çalışmaz ve değiştirilmez.
3. **Zamanı:** uygulama açılırken değil, deploy'da tek ve ayrı bir adımda.
4. **Veri işlemleri:** büyük olanlar migration'a konmaz, bir kez çalıştırılan ayrı komut olur.
5. **Canlıya ilk geçiş:** başlangıç noktası önce "çalıştı" diye işaretlenir. İşaretlenmezse Laravel dolu veritabanını yeni sanıp şemayı yüklemeye kalkar; denemede bu yükleme hata verip durdu ve hiçbir şeyi değiştirmedi. İşaretleme komutu, veritabanı tam olarak 111 dosyanın sonucunda değilse reddeder.
6. **Kayıt tablosu `own_portal` içinde olmalı.** Laravel'de tablonun adı sabit (`migrations`) ve veritabanını yaklaşık 30 proje paylaşıyor; başka bir projenin aynı adlı tablosuyla karışmamalı. Denedim: bizim tablomuz yokken Laravel başka projenin tablosunu kullandı ve "bekleyen iş yok" dedi. İşaretleme komutu bu yüzden tabloyu önce `own_portal` içinde açar.

## 4. Değişmeyecekler

Bunlar tartışma konusu değil. Go reposunda bugün testle korunan 247 kural var (`docs/ENFORCED-RULES.md`); hiçbir faz, kendi alanındaki kuralların Rust testleri yeşil olmadan bitmez. En kritik olanlar:

- **Client API v1 aynı cevabı verir.** Bayt bayt karşılaştırılır.
- **Eşleme fiyatı bulur, ürünü asla.** Müşteri kazanan tedarikçinin içeriğini görür.
- **Her rezervasyon denemesi, tedarikçi aranmadan önce satır olarak yazılır.** Hiçbir şey otomatik iptal edilmez.
- **Kredi, tedarikçiden önce kilit altında ayrılır.** Kilit sırası aynen korunur.
- **Defter yalnız eklenir.** Düzeltme yeni satırdır.
- **Yabancı rezervasyon 404'tür.** Kimlik sistemleri birbirinin anahtarını kabul etmez.
- **Emin olunmayan yerde kapalı kalınır:** erişim kuralları, tedarikçi hesapları, test modu.
- **Eşleme puanları bit düzeyinde aynıdır.** Birleştirme geri alınamaz.
- **Go'nun şifreleyip sakladığı tedarikçi bilgisi Rust'ta açılır,** geçiş boyunca tersi de geçerlidir. Bir rezervasyonun iptali yıllar sonra bile buna bağlı.
- **Para hesabı bugünkü yuvarlamayla taşınır.** Ondalık tipe geçiş, eşitlik kanıtlandıktan sonra ayrı bir iştir.

## 5. Ne taşınır, ne değişir, ne bırakılır

**Olduğu gibi taşınır:** SQL metinleri, fiyat ve iptal kuralları, eşleme puanlaması, hata kodları, web arayüzlerinin mevcut dosyaları.

**Yeniden tasarlandı** (raporlardaki bilinen zayıflıklar). Sağdaki sütunu 26 Aralık'ta koddan tek tek kontrol ettim:

| Bugün | Yeni sistem |
| --- | --- |
| Aynı teklif bellekte üç ayrı biçimde duruyor | Her teklif bir kez tutulur; ekran ve fiyat teyidi aynı kayıttan okur (bölüm 2) |
| Teklifler tek sürecin belleğinde; her deploy'da kaybolur, ikinci kopya açılamaz | Şimdilik burada da öyle. Depo tek bir yerde duruyor (`crates/search/src/registry.rs`); ortak depo Faz 8'in işi (K6) |
| Expedia dışındaki tedarikçilerde rezervasyon çağrısı istemcinin bağlantısına bağlı; bağlantı koparsa sonuç belirsiz kalır | Bütün tedarikçilerde çağrı ve kayıt istekten bağımsız tamamlanır |
| Tedarikçi eşzamanlılığı yalnız arama başına sınırlı | Motorda bugünkü gibi. Tedarikçi başına genel sınır ve cevap vermeyen tedarikçiyi bir süre dışarıda bırakmak tedarikçi servisinin işi (S14) |
| Migration'lar her açılışta kilitsiz çalışır, 15 dakikaya kadar bekletebilir | Deploy'da ayrı adım |
| Senkron işleri ve istatistikler sunucunun içinde çalışır, deploy'da ölür | Eşleme işleri ayrı süreçte çalışan komutlar. İstatistikleri sunucu sayar, yarıda kalan sayım açılışta yeniden başlar. İçerik senkronu bu projenin dışında (S14) |
| Retail her ara sonuçta bütün otelleri yeniden fiyatlar ve saklar | Fiyat saklanmaz; ara sonuç ancak biri okuyunca fiyatlanır |
| Partner başına hız sınırı yok | Sınır var; v1'de davranış değiştirdiği için kapalı geliyor (S53) |
| Ölçümler yalnız o an elle görülebiliyor, bellek yok | Bellek, süreler ve hatalar bir programın okuyabileceği sayfada (`/metrics`, S47). Rezervasyon sonuçları veritabanında ve portalın ilk sayfasında |

**Bırakılır:** okunmayan `property_translations` yazımı, ölü kod, 22. bölümde listelenen ve hâlâ açık olan hatalar. Hataların her birini taşıma sırasında sana tek tek soracağım: v1'de görünen bir hatayı düzeltmek de davranış değişikliğidir.

**Bu projeye girmez:** data-sync. Go kütüphanesinin bugünkü etiketiyle çalışmaya devam eder.

## 6. İki sistem yan yana nasıl yaşar

- **Geçiş birimi uç nokta değil, müşteridir.** Teklifler tek sürecin belleğinde durduğu için arama ve fiyat teyidi aynı sistemde kalmak zorunda. Bir müşteri bütünüyle ya Go'da ya Rust'ta olur.
- **Yönlendirmeyi Traefik yapar.** Retail zaten ayrı bir host. Partnerin anahtarı istek başlığında geldiği için API trafiği anahtara göre ayrılabilir. Denendi, çalışıyor: REST ve gRPC doğru sisteme gidiyor, tanınmayan anahtar Go'da kalıyor, partneri geri çevirirken istek kaybolmuyor. Kural ayrı bir Traefik dosyasında durursa değişiklik deploy gerektirmez.
- **Tek sahipli işler sırayla devredilir, o ana kadar Go'da kalır:** retail işleri Faz 5'te, askıdaki rezervasyonların takibi Faz 6'da, eşleme taramaları Faz 7'de, migration Faz 8'de geçer. Biçimler aynı kaldığı sürece Go, Rust'ın yazdığı satırları da işler.
- **Kilitler birebir aynıdır.** Kredi kilidinin numarası ve sırası iki sistemde aynı olmazsa aynı kredi iki kez harcanabilir.
- **Her rezervasyon yazımı, partner bildirimini aynı transaction'da ekler.** Bunu unutan bir Rust kodu bildirimi sessizce kaybeder.
- **Oturum günlüğü ayrı klasöre yazılır.** Geçiş anında süren bir oturumun kaydı ikiye bölünür; bunu kabul ediyoruz.
- **Laravel'in kendi tabloları (oturum, kuyruk gibi) ancak gerekirse açılır** ve hangi şemaya konacağı o zaman sana sorulur. Geçiş boyunca canlı şemayı yalnız Go değiştirir.
- **Bağlantı bütçesi paylaşılır.** Sunucuda 200 bağlantı sınırı var ve yaklaşık 30 projeyle ortak; Go en fazla 25 kullanacak şekilde ayarlı.
- **Geri dönüş yönlendirmeyledir.** Müşteri Go'ya geri alınır. Rust'ın yazdığı rezervasyonu Go iptal edebildiği için veri taşımak gerekmez. O anda açık olan aramalar kaybolur, müşteri yeniden arar.

### Go değişirken nasıl eşit kalırız

Go'da geliştirme durmuyor (K3). Son 7 günde orada 452 dosya değişti, yani takip elle yapılamaz.

- **Taşınan her parçanın Go'daki kaynağı kayıtlı:** `parity/go-sources.txt`. Bugünkü temel, Go `main`'inin `2ef616b` commit'i.
- **`parity/go-changes.sh` farkı gösterir.** Taşınmış bir parçanın kaynağı değiştiyse adını, dosyalarını ve commit'lerini yazar.
- **Kontrol her fazın başında, sonunda ve her müşteri geçişinden hemen önce yapılır.** Değişiklik Rust'a taşınır, karşılaştırma kayıtları Go'dan yeniden alınır, temel ileri çekilir. Rapor boş değilse müşteri geçirilmez.
- **Müşterisi Rust'a geçmiş bir alanda** Go'da yapılan değişiklik, Rust'a da yazılmadan o müşteriye ulaşmaz.
- **Bedeli:** taşınmış alanlardaki her Go değişikliği ikinci kez yazılır. Bunu azaltmak için az değişen parçalar önce, çok değişenler geçişe yakın taşınır.
- **İlk değişiklik geldi (24 Aralık 2026):** Go'nun arama birleştirmesi artık teklifleri daha az kopyalıyor. Cevaplar aynı, bu yüzden Rust'ta değişecek bir şey yok. Bölüm 2'deki Go bellek ölçümü bu değişiklikten sonra tekrarlandı.

## 7. Fazlar

Her faz bir çıkış şartıyla biter. Şart sağlanmadan sonraki faza geçilmez. Faz 2, 3 ve 4 satış hattıdır; Faz 7 (içerik ve eşleme) onlardan bağımsızdır ve paralel yürüyebilir.

### Faz 0: Temel ve kanıt

Amaç, büyük işe girmeden en riskli varsayımları denemek.

- Rust ve Laravel CLI kurulumu, resmi iskelet: yapıldı. Uygulama açılıyor, testleri geçiyor ve migration'lar ikinci çalıştırmada tekrar çalışmıyor.
- Karşılaştırma verisinin çıkarılması. Go'daki kayıtların çoğu yalnız beklenen cevabı tutuyor, girdiler Go test kodunun içinde. Bir kerelik bir araçla dosyaya alınacak.
- **Bellek ölçümü yapıldı** (bölüm 2). Teklif havuzu ve arama birleştirmesi Rust'ta hazır, Go ile aynı cevabı veriyor.
- Sekiz deney (23 Aralık 2026). Hepsi bu bilgisayarda, geçici veritabanlarında çalıştı; tekrar çalıştırma yolu [`parity/README.md`](../parity/README.md) dosyasında.

| # | Soru | Sonuç |
| --- | --- | --- |
| 1 | Laravel, v1 ve gRPC tek süreçte çalışıp birlikte düzgün kapanıyor mu? | **Evet.** Üçü de veritabanına ulaşıyor. Kapanışta yeni bağlantı alınmıyor, süren dört istek ve müşterisi gitmiş bir iş tamamlanıyor. Süre dolunca v1 ve gRPC cevapsız kesiliyor (tuzak 7) |
| 2 | v1'in kayıtlı cevapları bayt bayt aynı mı? | **Cevap gövdeleri evet.** REST'te 7.600'den fazla kayıtlı cevap ve gRPC'de 3.700 mesaj bayt bayt aynı. Kalan fark uç durumlarda: `-0` ve boş anahtar gibi değerler gRPC'de anlamca aynı ama baytı farklı, bilinmeyen gRPC alanları düşüyor. İsteğin okunması ve HTTP davranışı ise kendiliğinden aynı değil; onları Faz 3'te ayrıca yazdım |
| 3 | Eşleme puanları sıfır farkla mı? | **Evet.** 186.811 satırda fark sıfır (Go, amd64 işlemcide). Go'nun kendi kayıtlarının yanına, onların hiç tetiklemediği kuralları da çalıştıran zor örnekler eklendi. Otomatik birleştirme kararı ile destinasyon eşlemesi bu denemede yoktu, Faz 7'de taşındı |
| 4 | Şifreli tedarikçi bilgisi iki yönde açılıyor mu? | **Evet.** Go'nun 10 kaydını Rust, Rust'ın 10 kaydını Go açtı. Yanlış anahtar ve tek baytlık değişiklik reddediliyor |
| 5 | Başlangıç şeması aynı mı, dolu veritabanında tekrar çalışan bir şey var mı? | **Aynı, tekrar yok.** Şema ve başlangıç verisi aynı. Dolu kopyada, kayıt tablosu dışında, işaretleme ve `migrate` öncesi ile sonrası birebir aynı; Go da sonrasında bekleyen iş görmüyor |
| 6 | Go ve Rust aynı anda yazarken kredi kilitleri doğru mu? | **Evet.** Limit hiç aşılmadı, kilitlenme olmadı. Kilidi bilerek kapattığımız kontrolde limit aşıldı, yani deney hatayı yakalıyor |
| 7 | PgBouncer arkasında, zaman aşımları dahil çalışıyor mu? | **Evet, iki şartla:** tuzak 6'daki ayar kapalı olmalı; `search_path` ve zaman aşımı bağlantıda değil veritabanı kullanıcısında tanımlanmalı |
| 8 | Traefik partner anahtarına göre ayırabiliyor mu? | **Evet,** REST ve gRPC için (bölüm 6) |

- **Test veritabanı hazır** (23 Aralık 2026). Yereldeki `booking_engine` veritabanından yalnız okuyarak yedek alındı ve bu projenin kendi container'ına geri yüklendi: 100 tablo, bütün satır sayıları aynı, 1,4 GB. Testler bunun klonlarında çalışır; asıl kopyaya yazılmaz. Klonda başlangıç işareti kondu, `migrate` bekleyen iş bulmadı, satırlar değişmedi, Go da sonrasında bekleyen iş görmedi. Betik: `parity/test-db/copy.sh`.
- Go'nun arama süresi ve işlemci ölçümü üretimden değil bu kopyadan alındı; aramanın Rust karşılığı gerektiği için Faz 3'te yapıldı ([`parity/search-time`](../parity/search-time/README.md)).

**Çıkış şartı:** sekiz deney geçer, test veritabanı hazırdır. Karşılandı. **Karar noktası:** devam, Laravel yerine düz Axum'la sürme ya da durma.

### Faz 1: Çekirdek

Ortak tipler, veritabanı katmanı, dört kimlik sistemi, oturum günlüğü.

**Çıkış şartı:** gerçek bir partner isteğinin imzası iki sistemde aynı sonucu verir; Go'nun günlük dosyası Rust'ta okunur. **Canlıya etkisi:** yok.

**Bitti (24 Aralık 2026).**

- **İmza:** Go'ya sorulan 5.055 istek (doğru, yanlış, süresi geçmiş) REST'te ve gRPC'de Rust'ta aynı cevabı alıyor (gRPC'de ASCII dışı başlıklar hariç; protokol onları zaten taşımaz). Anahtarlar uydurma; gerçek bir partnerin anahtarı kullanılmadı.
- **Diğer girişler:** portal, dahili API ve retail oturumları ile parolalar Go'nun biçiminde. Geçişte kimse yeniden giriş yapmaz.
- **Günlük:** Go'nun yazdığı klasör Rust'ta, Rust'ın yazdığı Go'da okunuyor. Birinin başlattığı oturumu diğeri sürdürebiliyor.
- **28 Aralık 2026 eklemesi:** partner, anahtarı ve gizli anahtarıyla bir saatlik bir erişim anahtarı alıp isteklerini onunla gönderebiliyor (OAuth 2.0). İmza yöntemi de aynen çalışıyor. Partner anahtarları artık veritabanında duruyor ve portaldan yönetiliyor (S54).
- **Go'dan bilerek ayrılan yer (artık yalnız anahtarlar aktarılırken geçerli):** `API_CLIENTS` içinde kurum adı yazılıysa Go adı okuyor ama kullanmıyor, partneri 1 numaralı kurumda çalıştırıyor. Rust adı kullanıyor; tanımadığı adda açılmıyor.
- Giriş ve çıkış sayfaları bu fazda yok; portal ve retail ekranlarıyla birlikte geldi (Faz 5 ve 6).

### Faz 2: Tedarikçiler

**Bu projeden çıktı (24 Aralık 2026).** Karar: entegrasyonlar ayrı kütüphanede kalır, orası büyük ihtimalle bir servise dönüşür. Bu proje yalnızca booking-engine'in kendisidir.

- Motor tedarikçiyi tek bir arayüzün arkasında görür (`crates/supplier`): ara, fiyatı teyit et, rezerve et, oku, iptal et. Servis hazır olmadığı için geliştirme ve testler uydurma bir tedarikçiyle yapıldı.
- Servisin biçimi açık: [SORULAR.md](SORULAR.md) S14.
- Karardan önce yazılan entegrasyon kodu projenin dışında, `storage/parked/suppliers` klasöründe duruyor.

**Faz 4 için ön şart:** gerçek rezervasyondan önce o servis hazır olmalı.

### Faz 3: Arama ve sözleşme yüzeyi

**Aramanın içi ve partnere açılan arama uçları bitti (24 Aralık 2026).** Yer bulma, otel seçimi, erişim kuralları, tedarikçi çağrıları, içerik, birleştirme, canlı akış, saklanan arama ve teklif kaydı `crates/search` içinde. Aynı veritabanı kopyasında ve aynı uydurma tedarikçilerle Go'da kaydedilen 549 cevabın hepsi aynı çıktı. Partner uçları (REST, canlı akış, gRPC) Go'nun gerçek sunucularından kaydedilen 677 istekle karşılaştırıldı; onlar da aynı. Süre ve bellek de ölçüldü (aşağıda).

**Süre ve bellek (24 Aralık 2026).** Aynı bilgisayar, aynı veritabanı kopyası, aynı uydurma tedarikçiler; istekler gerçek HTTP üzerinden, iki servis de son 15 dakikanın tekliflerini tutuyor:

| | Bugünkü Go | Rust |
| --- | --- | --- |
| Saniyede biten arama (8 eşzamanlı) | 136 | 287–301 |
| Ortanca süre / en yavaş %5'in başladığı süre | 41 / 178 ms | 20 / 70 ms |
| Arama başına işlemci süresi | 26 ms | 7–8 ms |
| Yük altında kullanılan bellek (24 eşzamanlı) | 610 MB | 207–286 MB |

Yani Rust yaklaşık iki kat fazla arama bitiriyor, üçte bir işlemci ve yarıdan az bellek kullanıyor. Bellekteki aralık, bellek ayırıcı seçiminden geliyor: mimalloc 286, jemalloc 230, sistemin kendisi 207 MB. Seçilen jemalloc (S21). Gerçek tedarikçiler saniyeler içinde cevap verdiği için müşterinin beklediği süre pek değişmez; değişen, bir sunucunun kaldırabileceği yük. Ölçüm bu bilgisayarda, kısa sürede ve üretilmiş tekliflerle yapıldı; canlı trafik değil. Tekrar çalıştırma yolu: [`parity/search-time`](../parity/search-time/README.md).

**İçerik ve destinasyon uçları da bitti (24 Aralık 2026).** Otel listesi, otel detayı, odalar, tedarikçinin ham belgesi, bölgeler, yazarken öneri, sayaçlar ve kurlar hem REST hem gRPC üzerinden çalışıyor. Go'dan kaydedilen 2.812 isteğin hepsinde cevap aynı. Görsel bağlantıları istenirse Go'daki gibi kendi adresimizle veriliyor (varsayılan kapalı); görsellerin kendisini de artık bu servis sunabiliyor (S20). Döviz kurları da artık 6 saatte bir kaynağından yenileniyor. Rezervasyon uçları Faz 4'te.

- Destinasyon, aday seçimi, tedarikçi çağrıları, birleştirme, canlı akış.
- v1 REST, akış ve gRPC okuma uçları. Axum'un varsayılan davranışı Go'dan yirmiden fazla yerde ayrılıyor (bulunamayan yol, yanlış metot, boş ya da büyük gövde, sıkıştırma gibi). Go'nun davranışı `parity/goldens/v1/http_behaviour.jsonl` dosyasında kayıtlı; farkları tek tek kapattım. İstek okuyucusu da bizim yazdığımız ayrı bir parça.
- Karşılaştırma, uydurma tedarikçi teklifleriyle ve test kopyasında yapılır: iki motor da aynı teklifleri alır. Canlı aramaları iki sisteme birden göndermek tedarikçi çağrılarını ikiye katlar; bunu ancak küçük bir örneklemle ve senin onayınla yaparız.
- Arama neredeyse salt okunur: tek yazdığı şey, bir destinasyonun harita parçaları ilk kez gerektiğinde oluşturduğu önbellek tablosu.

**Çıkış şartı:** aynı girdiyle aynı otel, fiyat ve sıra; arama süresi ve bellek Go'nun referansından kötü değil. **Canlıya etkisi:** onaylı örneklem dışında yok.

### Faz 4: Rezervasyon ve ilk geçiş

**Fiyat teyidi ve rezervasyon oluşturma bitti (24 Aralık 2026).** İkisi de REST ve gRPC üzerinden, uydurma tedarikçilerle ve test kopyasında çalışıyor; gerçek tedarikçi yok. Go'nun gerçek sunucularından 3.953 fiyat teyidi ve 1.342 rezervasyon isteği kaydedildi; cevap, tedarikçiye sorulanlar, tablolara yazılan satırlar ve oturum günlüğü aynı çıktı. Senaryoların içinde onaylanan, bekleyen, reddedilen ve sonucu belirsiz kalan rezervasyonlar, fiyat değişiklikleri, kredi sınırı, tekrarlanan istekler ve webhook kayıtları var. Bilerek ayrıldığım yerler [`SORULAR.md`](SORULAR.md) içinde (S22, S23, D10–D13). Sırada rezervasyonu okuma ve listeleme, sonra iptal ve değişiklik var.

**Rezervasyonları okuma da bitti (24 Aralık 2026).** Liste, tek rezervasyon, misafir düzeltme ve otel bildirimleri REST ve gRPC üzerinden çalışıyor. Elle hazırlanmış 160 rezervasyona Go'nun gerçek sunucularından gönderilen 1.588 isteğin hepsinde cevap, yazılan satır, partnere giden olay ve oturum günlüğü aynı çıktı.

**İptal de bitti (25 Aralık 2026).** Bütün rezervasyonun ya da tek tek odaların iptali ve "şimdi iptal etsem ne öderim" sorusu REST ve gRPC üzerinden, uydurma tedarikçilerle çalışıyor. İade hesabı 6.000 örnekte, iptalin tamamı 1.239 rezervasyona gönderilen 4.046 istekte Go ile aynı çıktı: cevap, tedarikçiye söylenen, yazılan satırlar ve partnere giden olaylar. Senaryoların içinde yarım kalan, reddedilen ve sonucu belirsiz iptaller var. Elle yazılan testler aynı anda gelen iptalleri, bağlantıyı kesen müşteriyi ve kaydedilemeyen sonucu deniyor. Bilerek ayrıldığım yerler [`SORULAR.md`](SORULAR.md) içinde (S26, D17, D18); sana bir soru da var (S25).

**Değişiklik de yazıldı (25 Aralık 2026).** Bir rezervasyonu başka tarihe ya da odaya taşımak (önce yenisi yapılır, onaylanınca eskisi iptal edilir), "değiştirsem ne öderim" sorusu ve isim ya da özel istek değişikliği çalışıyor. Tedarikçi çevrimiçi yapamıyorsa ona e-posta gidiyor; testlerde hiçbir e-posta dışarı çıkmıyor. Go'dan kaydedilen 720 rezervasyona gönderilen 4.399 istekte cevap, tedarikçiye söylenen, e-postalar, yazılan satırlar ve partnere giden olaylar aynı çıktı. Elle yazılan testler aynı anda gelen değişiklikleri ve iptalleri, bağlantıyı kesen müşteriyi ve e-posta ayarı olmayan sunucuyu deniyor. Sana iki soru var (S27, S28), bilerek ayrıldığım yerler D19–D21.

**Mesajlaşma ve webhook'lar da yazıldı (25 Aralık 2026).** Partner bir rezervasyonun mesajlarını okuyup yazabiliyor; webhook adresini kaydedebiliyor, imza anahtarını yenileyebiliyor, deneme bildirimi gönderebiliyor, eski bildirimleri görüp yeniden gönderebiliyor. Go'dan kaydedilen 687 mesaj isteğinde ve 1.375 webhook isteğinde cevap ve yazılan satırlar aynı çıktı. Gönderim ayrı testlerle denendi: imza, artan aralıklarla yeniden deneme, iki sunucunun aynı bildirimi iki kez göndermemesi ve iç ağdaki adreslere hiçbir zaman gitmemesi. Testler makine dışına hiçbir şey göndermiyor, gönderim ayarı da kapalı duruyor (D27). Sana bir soru var (S29), bilerek ayrıldığım yerler D22–D27.

**Askıdaki rezervasyonların takibi de yazıldı (25 Aralık 2026), kapalı duruyor.** Tedarikçiden cevap gelmeyen rezervasyon beş saniyede bir yoklanıp sonuca bağlanıyor: tedarikçide varsa rezervasyon oluyor ve partnere bildiriliyor, yoksa başarısız sayılıyor, anlaşılamıyorsa operasyona bırakılıyor. Dakikada bir de iki iş yapılıyor: müşteriye "olmadı" denmiş ama tedarikçide kalmış olabilecek rezervasyonlar soruluyor, otel onayını bekleyen değişikliklerde yenisi onaylanınca eskisi iptal ediliyor. Go'dan kaydedilen 1.260 uydurma durumda tedarikçiye sorulanlar, yazılan satırlar ve oturum günlüğü aynı çıktı. Elle yazılan testler iki sunucunun aynı işi almamasını ve bekleyenlerin ötekileri tıkamamasını deniyor. Ayarı `BOOKING_RECONCILE`; Faz 6'da Go'da kapanıp burada açılacak (D28). Sana bir soru var (S30), bilerek ayrıldığım yerler D28–D30.

- Fiyat teyidi, rezervasyon, iptal, oda iptali, değişiklik, partner webhook'ları. Askıdaki rezervasyonların takibi de burada, ama Faz 6'ya kadar kapalı durur.
- Geçiş sırası: test anahtarları, kendi kontrol ettiğimiz bir canlı anahtar, sonra partner.

**Ön şart:** ilk canlı geçişten önce `own_portal` için geri yüklenerek denenmiş bir yedek (bölüm 8, madde 1).

**Çıkış şartı:** para ve durum senaryolarının tamamı iki sistemde aynı satırları yazar; partner Rust'ta kesintisiz çalışır. **Geri dönüş:** yönlendirmeyi Go'ya çevirmek.

### Faz 5: Retail

**İlk dilim bitti (25 Aralık 2026): acenteler.** Giriş ve çıkış, profil ve parola, acente ağacı, acentelerin kullanıcıları ve rolleri, kredi, defter, ödeme kaydı, kart komisyonları ve logo. Retail kendi adresinde çalışıyor (`RETAIL_HOST`), orada başka hiçbir şey açılmıyor. Uydurma 13 acenteye Go'da gönderilen 1.587 istekte cevap ve yazılan satırlar aynı çıktı; bilerek ayrıldığım yerler [`SORULAR.md`](SORULAR.md) içinde (D32–D34). Elle yazılan testler parola denemesinin yavaşlatılmasını, acentenin son yöneticisini kaybetmemesini ve aynı anda gelen değişiklikleri deniyor.

**İkinci dilim bitti (25 Aralık 2026): arama ve fiyatlama.** Acente aramayı başlatır, ilk oteller en hızlı tedarikçi cevap verince gelir, sayfa kalanını canlı alır. Her acente kendi zincirinin fiyatını, vergileri ve iptal koşullarını görür. Go ile iki ayrı karşılaştırma yapıldı: üretilmiş 4.000 sonucun (25.854 fiyat) her birinde acentenin gördüğü aynı, uygulama üzerinden yapılan 233 aramada (509 adım) cevaplar ve arama günlüğü aynı. Bilerek ayrıldığım yerler D35–D37.

**Üçüncü dilim bitti (25 Aralık 2026): fiyat teyidi ve krediyle rezervasyon.** Acente fiyatı teyit ettirir, krediyle rezervasyon yapar, listesini ve tek rezervasyonu görür, misafirin bilgisini düzeltir. Para, tedarikçiye sorulmadan önce zincirin her katında ayrılır; rezervasyon olmazsa geri verilir, sonucu bilinmiyorsa bekler ve her dakika bakılır. Uydurma dört acenteyle Go'da yapılan 302 aramada (1.828 istek) cevaplar, tedarikçiye sorulanlar, defter satırları ve oturum günlüğü aynı çıktı. Elle yazılan testler sayfayı kapatan acenteyi, aynı krediyi harcamaya çalışan iki rezervasyonu ve yarıda kesilen kayıtları deniyor. Bilerek ayrıldığım yerler D38–D41. E-postalar altıncı dilimde.

**Dördüncü dilim bitti (25 Aralık 2026): iptal.** Acente rezervasyonun tamamını ya da bazı odalarını iptal eder, önce ne kadar geri alacağını görür. Para zincirin her katına kendi koşullarıyla döner. Tedarikçinin iptal edip etmediği bilinmiyorsa rezervasyon incelemeye alınır ve bir operatör sonucu bulunca kendiliğinden kapanır. Portalda bir operatör acentenin rezervasyonunu iptal ederse acenteye para hemen döner, kimin iptal ettiği bizde kayıtlı kalır. Uydurma 1.400 rezervasyonda Go'da yapılan 4.200 işlemde cevaplar, tedarikçiye sorulanlar, defter, oturum günlüğü ve operatör kayıtları aynı çıktı. Elle yazılan testler sayfayı kapatan acenteyi, aynı anda gelen iki iptali ve yazılamayan iadeyi deniyor. Bilerek ayrıldığım yerler D42–D44. E-postası altıncı dilimde.

**Beşinci dilim bitti (25 Aralık 2026): kart ödemesi.** Acente bir ya da birkaç kartla öder. Para önce kartta tutulur, rezervasyon olunca çekilir, olmazsa serbest bırakılır. İptalde karta düşen pay iade edilir, acentenin komisyonu da aynı oranda geri alınır. Sağlayıcının bildirimleri işlenir; yarıda kalan ödemelere beş dakikada bir bakılır. Uydurma bir sağlayıcıyla Go'da yapılan iki kayıt karşılaştırıldı: 271 örnekte (4.220 adım) ödemeden iadeye bütün yol, 1.400 rezervasyonda (4.164 adım) iptal ve iadeler. Cevaplar, sağlayıcıdan ve tedarikçiden istenenler, kartların durumu ve defter aynı çıktı. Gerçek bir sağlayıcıya hiç bağlanılmadı; canlıdan önce sağlayıcının deneme hesabıyla bir deneme şart. Go'da Stripe ile ilgili bir hata buldum (S32), bir sorum var (S33); bilerek ayrıldığım yerler D43 ve D45–D48.

**Altıncı dilimin ilk parçası bitti (25 Aralık 2026): değişiklik.** Acente rezervasyonunu başka tarihe, odaya ya da otele taşır. Önce yenisi yapılır, onaylanınca eskisi iptal edilir; misafir hiçbir an odasız kalmaz. Otel hemen cevap vermezse ikisi de durur, cevap gelince kontrol eskisini iptal eder. Uydurma 302 örnekte (yaklaşık 5.000 adım, 154 değişiklik) Go ile aynı çıktı. Elle yazılan testler sayfayı kapatan acenteyi, arada kapanan sunucuyu, üst üste gelen değişiklikleri ve iptal edilemeyen eski rezervasyonu deniyor. Bir sorum var (S34); bilerek ayrıldığım yerler D49–D51.

**İkinci parçası da bitti (25 Aralık 2026): belgeler.** Voucher, proforma ve yüklenen faturanın indirilmesi; Türkçe ve İngilizce, acentenin logosuyla. Uydurma 260 rezervasyonun 1.015 belgesinde her satırın metni, yeri, boyu ve rengi Go ile aynı çıktı. Bilerek ayrıldığım küçük yerler D52–D55.

**Üçüncü parçası da bitti (25 Aralık 2026): e-postalar.** Onay, otelden gelen onay, yapılamayan rezervasyon, değişiklik, iptal, oda iptali, kredi uyarısı ve voucher paylaşımı; acentenin dilinde, onaylarda voucher ekiyle. Go'dan alınan iki kayıtta, 3.981 adımda giden 514 e-postanın alıcısı, konusu, düz metni, HTML'i ve günlük satırı Go ile aynı çıktı. Hiçbir e-posta bu bilgisayardan çıkmadı. Bilerek ayrıldığım yerler D56–D58; kalıcı kuyruk S35.

**Dördüncü parçası da bitti (25 Aralık 2026): raporlar ve dosyalar.** Dönem özeti (acente başına rezervasyon sayıları, satış, maliyet, iade ve bakiyeler) ile rezervasyonların ve carinin CSV ya da Excel dökümü; Türkçe ve İngilizce. Go'dan alınan 1.203 cevabın hepsi aynı çıktı: rakamlar, CSV dosyalarının her harfi ve Excel dosyalarının her hücresi. Bilerek ayrıldığım yerler D59–D63.

**Beşinci parçası da bitti (25 Aralık 2026): API müşterisine bağlı acente.** Bir kök acente, bağlı olduğu API müşterisinin rezervasyonlarını görüyor, listeliyor, voucher'ını alıyor, tamamını ya da tek odasını iptal ediyor, otele istek iletiyor ve rezervasyonu siteden yeni bir konaklamayla değiştiriyor. İptalde müşterinin kendi şartları ve kredisi geçerli; kimin yaptığı kayıtta duruyor. Bu rezervasyonlar raporlara ve dökümlere de giriyor. Go'dan alınan yaklaşık 7.800 adım, 148 voucher ve giden e-postalar aynı çıktı. Bilerek ayrıldığım yerler D64–D66.

**Altıncı parçası da bitti (25 Aralık 2026): teklifler.** Acente, aramada bulduğu odaları bir teklifte topluyor, üzerine komisyon ve kâr koyuyor, fotoğraflı PDF'ini Türkçe ya da İngilizce alıyor ve müşterisine e-postayla gönderiyor. Go'dan alınan 4.506 adım, 315 belge ve 162 e-posta aynı çıktı. Bilerek ayrıldığım yerler D67–D71.

**Yedinci parçası da bitti (25 Aralık 2026): anlaşmazlık, destek ve Salesforce.** Acente bir rezervasyon için kanıt ekleyerek anlaşmazlık açar, asistana sorar, bilet açar; bunların her biri Salesforce'ta bir Case olur, ekibin cevabı ve durumu geri gelir. Go'dan alınan 3.294 istek ile uydurma bir Salesforce'a yapılan 1.069 istek aynı çıktı. Gerçek Salesforce'a ve yapay zekâya hiç bağlanılmadı. Bilerek ayrıldığım yerler D72–D76; iki sorum var (S36, S37).

**Ekranlar da bağlandı (25 Aralık 2026).** Go'nun acente sayfaları olduğu gibi alındı (`parity/web.sh`) ve Rust'tan sunuluyor. Gerçek bir tarayıcıda tıklayarak baştan sona denedim: acente giriş yaptı, otel aradı, rezervasyon yaptı, iptal etti ve parası krediye geri döndü. Go'nun tarayıcı testleri de burada çalışıyor (sonucu Faz 6'da). Go'dan gelen giriş sayfasında bir açık buldum (S38).

**Arka plan işleri** (yarım kalan ödemeler, otel cevapları, Salesforce) yazıldı, hepsi ayarla kapalı. Geçiş gününe kadar bunları Go yapar.

- Acente ağacı, fiyat zinciri, defter, kart ödemesi, iptal kuralları, teklif, belge, e-posta, destek.
- Laravel ekranlarının asıl işi burada başlar. Mevcut arayüz dosyaları aynen sunulur, arkasındaki uçlar taşınır.

**Neden portaldan önce:** portaldaki operatör iptali ve acente adına rezervasyon, retail defterine de yazar; portal retail kodu olmadan taşınamaz. Retail'in portala böyle bir bağımlılığını görmedim, üstelik ayrı bir host'ta.

**Çıkış şartı:** her acente için defter toplamı iki sistemde kuruşu kuruşuna aynı; tarayıcı testleri yeşil. **Geri dönüş:** retail host'unu Go'ya çevirmek. **Ön şart:** Go'da küçük bir ayar (bölüm 8, madde 5). Kart ödemesi ve düzenlenebilir e-posta şablonları Go'da yapılırsa bu fazda taşınır (K3).

### Faz 6: Portal, yönetim ve back-office

- Portal ekranları, tedarikçi hesapları ve erişim kuralları, eşleme ekranları, operatör işlemleri, geliştirici sayfaları.
- Askıdaki rezervasyonların takibi bu fazın sonunda Go'dan Rust'a geçer.

**İlk dilim bitti (25 Aralık 2026): operatörün acente işleri.** Portala giriş ve çıkış, çalışılan kurumun seçimi; acente açma ve değiştirme, kullanıcılar, cari ve ödemeler, anlaşmazlık listesi, acente sitesinin ayarları, faturaların yüklenmesi ve e-postası. Uydurma kurumlar, kullanıcılar ve anahtarlarla Go'da yapılan 2.275 istekte cevaplar, yazılan satırlar ve 74 e-posta aynı çıktı. Bilerek ayrıldığım yerler D78–D81.

**İkinci dilim de bitti (25 Aralık 2026): API müşterileri.** Müşteri açma ve değiştirme, limit ve ödemeler, müşteriyi acenteye bağlama ve ayırma, bağlantı geçmişi, birlikte askıya alma, kurum ayarları. Uydurma verilerle 2.500 istekte cevaplar ve yazılan satırlar Go ile aynı çıktı. Bilerek ayrıldığım yerler D82–D85.

**Üçüncü dilim de bitti (25 Aralık 2026): tedarikçi kayıtları.** Tedarikçi açma ve değiştirme, ticari koşullar, bağlantı profilleri, şifreli giriş bilgileri ve onlara kimin baktığının kaydı, ek hesaplar, müşterinin ve acentenin hangi tedarikçiyi göreceği. Tedarikçiye bağlanan kod burada değil, yalnız kaydı burada. Uydurma tedarikçilerle 3.005 istekte cevaplar ve yazılan satırlar Go ile aynı çıktı. Bilerek ayrıldığım yerler D86–D89.

**Dördüncü dilim de bitti (25 Aralık 2026): arka ofis.** Rezervasyonun bütün satırlarıyla görülmesi, otel numaraları, satır değiştirme, ekleme ve iptal, sonucu bilinmeyen oda iptallerinin sonuçlandırılması, müşterinin değişiklik istekleri, fiyat anlaşmazlıkları, bildirimlerin yeniden gönderilmesi, ilk sayfadaki sayılar. Operatörün bir rezervasyona yaptığı her işlem oturum günlüğüne yazılıyor. Uydurma 200 rezervasyonda 2.600 istekte cevaplar, yazılan satırlar ve e-postalar Go ile aynı çıktı. Karşılaştırma bizde bir hata da buldu ve düzeltildi: bir kurumun operatörü, aynı rezervasyonda başka kurumun tedarikçisine ait oda iptalini sonuçlandırabiliyordu. Bilerek ayrıldığım yerler D90–D95, sorum S40.

**Beşinci dilim de bitti (25 Aralık 2026): yönetim ekranları.** Portal kullanıcıları ve şifreleri, programların token'ları, görselleri yükleyebilecek adresler ve kullanım sayıları, oturum günlüğünün listesi, içeriği ve metin olarak indirilmesi. Oturum ekranları, Go'nun yazdığı bir günlük klasörü iki serviste de açılarak karşılaştırıldı. Uydurma hesaplarla 2.000 istekte cevaplar ve yazılan satırlar Go ile aynı çıktı. Bilerek ayrıldığım yerler D96–D99, sorularım S41 ve S42.

**Altıncı dilim de bitti (25 Aralık 2026): harita düzeltmeleri ve vergi adları.** Bölgenin adı, ülkesi ve merkezi için operatörün düzeltmesi, bölgeyi bulan ek yazılışlar, bölge sınırının elle çizilmesi; tedarikçilerin vergi adlarının bizim vergi türlerimize eşlenmesi ve tedarikçinin istediği yasal metin. Yapılan değişiklik sonraki aramada hemen geçerli. Uydurma bölge ve tedarikçilerle 2.000 istekte cevaplar ve yazılan satırlar Go ile aynı çıktı. Bilerek ayrıldığım yerler D100–D101.

**Yedinci dilim de bitti (25 Aralık 2026): başkası adına arama ve rezervasyon.** Operatör portalda bir API müşterisi ya da acente gibi arar ve onun göreceği fiyatı, zincirdeki her katın payıyla birlikte görür. Tek otelde beğendiği fiyatı acente için teyit ettirir ve acentenin kredisiyle rezerve eder. Rezervasyon acentenin bir kullanıcısına yazılır; acente bunu bizim yaptığımızı görür, operatörün adı yalnızca bizim kaydımızda durur. Operatörün araması ve teklifi başkasına açılmaz. Uydurma verilerle 848 senaryoda cevaplar, tedarikçiye sorulanlar, defter satırları, e-postalar ve oturum günlüğü Go ile aynı çıktı.

**Sekizinci dilim de bitti (25 Aralık 2026): sayfalar.** Portal ekranları, geliştirici sayfaları (anahtarlar, API belgesi, Postman, gRPC tanımları, .NET paketi) ve oturum günlüğünün kendi adresi Rust'tan sunuluyor. Ekran dosyaları Go'dan olduğu gibi alınıyor (`parity/web.sh`). Partner API artık portalın adresinde cevap veriyor, ayrı kapısı kalktı. Ölçüm sayfası da burada (S47). Testler her ekranın bir adresi olduğunu, her sayfanın istediği bütün dosyaları bulduğunu ve kimin hangi sayfayı açabildiğini denetliyor. Bilerek ayrıldığım yerler D125–D132, sorularım S45, S46 ve S47.

**Dokuzuncu dilim de bitti (25 Aralık 2026): tedarikçiyle çözülecek işler.** Müşteriye "olmadı" dediğimiz ama tedarikçide açık kalmış olabilecek rezervasyonlar ve tedarikçinin onayladığından pahalıya yazdığı rezervasyonlar, operasyon ekibine Salesforce'ta Case olarak gider; fiyat farkı ayrıca hemen e-postayla bildirilir. Go'nun uydurma bir Salesforce'a yaptığı 628 istek aynı çıktı. Gerçek Salesforce'a bağlanılmadı. Ayarı `BOOKING_RECONCILE`, geçiş gününe kadar kapalı. Bilerek ayrıldığım yerler D133–D136.

**Go'nun tarayıcı testleri burada da geçiyor (25 Aralık 2026).** 480 testin (240'ı geniş, 240'ı dar ekranda) 472'si geçti, 6'sı yalnız öteki ekran boyuna ait olduğu için atlandı, 2'si kaldı. Kalan ikisi aynı test: tedarikçi formunu, sayfa kendini yeniden çizerken dolduruyor ve yazdığı alanlar siliniyor. Go'nun kendi sunucusunda da kalıyor (geniş ekranda 6 denemenin 5'i, dar ekranda 4 denemenin 4'ü), yani hata testin kendisinde. Bu testlerin çoğu ekranı hazır cevaplarla besler; kanıtladıkları şey sayfaların, girişin ve yetkilerin aynı olduğu. Cevapların aynı olduğunu yukarıdaki kayıtlar gösteriyor. Çalıştırma yolu: [`parity/browser`](../parity/browser/README.md).

**Kendin denemek için.** Aşağıdaki iki komut portalı ve acente sitesini bu bilgisayarda açar. Oteller test veritabanındaki gerçek katalogdan gelir, fiyatlar uydurmadır. Arama, rezervasyon, iptal ve iade sonuna kadar çalışır; hiçbir tedarikçiye, e-posta servisine ya da Salesforce'a bağlanmaz; yalnız otel fotoğrafları tedarikçilerin herkese açık adreslerinden yüklenir. Ctrl+C ile kapatınca yaptıkların test veritabanından silinir. İlk açılış derleme yüzünden birkaç dakika sürer ve yaklaşık 3 GB boş yer ister.

    docker start abeds-engine-db
    cargo test --workspace --test serve -- --ignored

- Portal: `http://127.0.0.1:8124`, kullanıcılar `browser-viewer` (izleyici), `browser-operator` (operatör), `browser-owner` (platform sahibi)
- Acente sitesi: `http://retail.localhost:8124` (Chrome ya da Firefox), kullanıcı `agent@browser.example`, 10.000 USD kredisi var
- Hepsinin şifresi `made-up-password`

**Çıkış şartı:** mevcut tarayıcı testleri Rust'a karşı yeşil; operatör ve izleyici yetkileri aynı; kimsenin oturumu kapanmaz. **Geri dönüş:** host'u Go'ya çevirmek.

### Faz 7: İçerik ve eşleme (paralel hat)

- Tedarikçilerin içerik senkronu (tedarikçiye bağlanan kısmın nerede duracağı S14 ile belli olur), coğrafya, vergi etiketleri, toplu içe aktarma, eşleme işleri.
- Önce kuru koşu: aynı veri kopyasında iki sistemin öneri dosyaları karşılaştırılır.

**İlk dilim bitti (25 Aralık 2026): eşleme masası.** Otel, oda ve bölge çiftlerinin listesi ve onlara verilen kararlar (tek tek ya da hepsi birden), yanlış eşlenen oteli ayırma, elle hazırlanan listenin yüklenmesi, eşleme işlerinin durumu ve eşlemenin ne kadar ilerlediği. Uydurma otellerle 1.700 istekte cevaplar ve yazılan satırlar Go ile aynı çıktı. Bilerek ayrıldığım yerler D103–D110, sorum S43.

**İkinci dilim bitti (25 Aralık 2026): eşleme işleri.** Aynı oteli, odayı ve bölgeyi bulan üç iş ile bekleyen çiftlerin gerekçesini yenileyen iş konsol komutu oldu (`match:hotels`, `match:rooms`, `match:destinations`, `match:annotate`). Aynı kopyada iki servisin öneri dosyaları ve birleştirdikleri karşılaştırıldı, **fark çıkmadı**:

| İş | Bakılan | Önerilen | Birleştirilen |
|---|---|---|---|
| Otel, tüm katalog | 12.107 otel | 1.276 | 215, ayrıca kuyrukta bekleyen 81 çift |
| Oda, tüm katalog | 6.758 otel (birden çok tedarikçili) | 2.996 | 2.583, ayrıca tek tedarikçi içinde 873 grup |
| Bölge | 202 bölge | 172 | 65 |
| Bekleyen çiftlerin gerekçesi | 1.452 çift | | |

Bilerek ayrıldığım yerler D111–D123.

**Üçüncü dilim (25 Aralık 2026): eşlemenin kanıtları.** Aynı oteli tanımaya yarayan fotoğraf, bina ve harita bilgisini toplayan beş iş de konsol komutu oldu (`evidence:import-buildings`, `evidence:find-buildings`, `evidence:import-places`, `evidence:find-places`, `evidence:hash-photos`). Uydurma bina, yer ve fotoğraflarla 1.800 otelde sonuçlar Go ile aynı çıktı; hangi fotoğraflara bakılacağı bütün katalogda karşılaştırıldı. Bilerek ayrıldığım yerler D137–D142, sorum S48.

**Dördüncü dilim (25 Aralık 2026): tedarikçinin otel listesi.** Henüz satmadığımız bir tedarikçinin gönderdiği otel dosyasını bizim otellerle eşleştirip Excel çıkaran iş de komut oldu (`match:hotel-list`, nasıl kullanıldığı `scripts/hotel-list/README.md`). Hiçbir oteli değiştirmez. Gerçek bir listeyle (Go'nun kendi deneme listesi, uydurma eklerle 6.780 satır) çıkan Excel'in bütün hücreleri Go'nunkiyle aynı. Aynı listeyi daha önce iki ayrı yöntem eşleştirmişti; ikisinin de aynı oteli gösterdiği ve bizde olan 4.711 otelin %97'sinde ilk önerimiz o otel. Bilerek ayrıldığım yerler D143–D148, sorum S49.

Oturum günlüğünün yedeği ve temizliği de komut oldu (`session-log:backup`, `session-log:prune`).

**Beşinci dilim (27 Aralık 2026): kendiliğinden eşleme.** Go'da o gün değişen kural buraya da geçti. Hangi tedarikçilerin karşılaştırılacağı bir listeden değil, oteli olan tedarikçilerden çıkıyor; yeni bir tedarikçi unutulamıyor. `match:all` üç işi sırayla çalıştırıyor, `match:all --supplier KOD` yalnız o tedarikçinin otellerine bakıyor. Birleştiren işler sıraya giriyor; Go'nun işleriyle bizimkiler de birbirini bekliyor. İçeriği gelmiş ama eşlenmemiş tedarikçi portalda uyarı olarak görünüyor. Odaları aynı diye birleştirilen otellerin adı da artık benzemek zorunda. Aynı oteli birkaç tedarikçi birden satıyorsa iş hepsini tek seferde birleştiriyor: bekleyen çift kalmayana kadar en çok beş tur atıyor. Go'nun o günkü kodundan alınan yeni kayıtlarda puanlar, birleştirmeler ve portalın cevapları aynı çıktı. İçerik gelince işi kimin başlatacağı S44.

Bu fazda yazılacak iş kalmadı. Tedarikçilerin içerik senkronu bu projenin dışında (S14).

**Çıkış şartı:** öneri dosyalarında sıfır fark. Birleştirme geri alınamadığı için otomatik birleştirme ancak bundan sonra Rust'a geçer.

### Faz 8: Devir

- Go kapatılır ve arşivlenir. Migration sahipliği Laravel'e geçer; başlangıç noktası canlının o günkü şemasına göre yenilenir.
- Teklifler ortak depoya alınır, kesintisiz deploy açılır.
- Para için ondalık tipe geçiş ayrıca değerlendirilir.

**Çıkış şartı:** Go bir ay boyunca hiçbir istek almamıştır.

## 8. Yeniden yazımı beklemeden Go'da yapılması gerekenler

Bunlar raporlardan geliyor ve bu projeye bağlı değil. Yeniden yazarken Go'da bulduğum 111 davranış ayrıca [`GO-FINDINGS.md`](GO-FINDINGS.md) dosyasında, en önemlileri başta duruyor.

1. **`own_portal` yedeği.** Rezervasyonlar, defter, krediler ve geri alınamaz birleştirmeler bu şemada ve bugün yedeklenmiyor. İkinci bir sistem canlıya yazmaya başlamadan önce **şart**. Bu projeden canlıya bağlanılmadığı için yedeği siz alırsınız.
2. **Üretim ölçümü.** Bugün bellek, gecikme ve hata oranı toplanmıyor. Olmazsa yeni sistemin daha iyi olduğunu gösteremeyiz.
3. **Rezervasyon çağrısının istemci bağlantısından ayrılması.** Expedia için bu hafta yapıldı. Juniper, HyperGuest ve iOL için `main`'de hâlâ açık görünüyor: istemci koparsa tedarikçide oluşan rezervasyonu bilmeyebiliriz.
4. **Kart ödemesi açılmadan önce** bilinen kredi limiti açığının kapatılması (S52). Go'nun kendi kural listesi de bunu şart koşuyor.
5. **Retail arka plan işleri için ayrı bir kapatma ayarı** (yalnız geçiş için, Faz 5'ten önce). Bugün bu işler ancak retail host ayarı kaldırılınca duruyor, ama o ayar operatör iptalinin retail defterini kapatmasını da durduruyor. İki sistem birden çalıştırırsa anlaşmazlık mesajları Salesforce'a iki kez gidebilir.
6. **Teklif kaydının dolup dolmadığına bakmak.** Go bunu `abeds_offer_registry_live_evicted_total` sayacıyla gösteriyor. Sayaç artıyorsa müşteriler bugün teklif kaybediyor; `SEARCH_OFFER_REGISTRY_CAPACITY` yükseltilmeli.

## 9. Riskler

| Risk | Neden ciddi | Önlem |
| --- | --- | --- |
| Hareketli hedef | Son 7 günde Go'ya 28 PR birleşti ve geliştirme durmuyor (K3) | Değişiklik takibi: `parity/go-changes.sh`; rapor boş olmadan müşteri geçirilmez (bölüm 6) |
| Framework kırılması | Üç haftada dört ara sürüm | İş kuralları bağımsız, SQL bizde; sürüm sabit, yükseltme planlı |
| Az trafik, az kanıt | Günde 100'den az arama | Kayıtlı ve üretilmiş senaryolar; süre yerine senaryo sayısı |
| Test verisi küçük | Kopyada 46 bin otel, 38 rezervasyon var, otel görseli kaydı yok; üretimde 785 bin otel | Eksik senaryolar üretilmiş veriyle kurulur; hız sonuçları üretime birebir taşınmaz |
| Sessiz sözleşme farkı | Alan sırası, boş değer, sayı ve tarih biçimi | Go'dan kaydedilen cevaplar her testte bayt bayt karşılaştırılıyor |
| Tedarikçi sertifikası | Takvimi bizde değil | Tedarikçiye bağlanan kod bu projenin dışında kaldı. S14'teki önerimde bugünkü kod aynen kalır; yine de her tedarikçiye yeni bir onay gerekip gerekmediği sorulmalı |
| Ekip deneyimi | Analiz belgesine göre ekip Go ve Laravel PHP biliyor, Rust'ı öğrenmesi gerekecek | Kurallar testle korunur; Faz 0 sonunda birlikte değerlendirme |

## 10. Senden beklenen kararlar

K1–K4 kararlaştırıldı. Açık kararlarda önerimle ilerliyorum; hepsi seçenekleri ve tercihimle [SORULAR.md](SORULAR.md) dosyasında, incelemeni bekliyor.

**K1. Framework ne kadar içeri girsin?**
- **Karar (23 Aralık 2026):** Her yerde Laravel for Rust; tek istisna v1 API ve gRPC. Para ve arama Laravel'in veritabanı katmanını düz SQL ile kullanır, para yazımları her zaman transaction içindedir. Migration'lar Laravel'in bir kez çalışan düzenine geçer.
- Elenenler: çekirdeğe ayrı bir veritabanı katmanı yazmak (fazla temkinliydi) ve Laravel'siz düz Axum + tonic (analiz belgesinin önerisi).

**K2. Veritabanı?**
- **Karar (23 Aralık 2026):** Aynı `own_portal` devralınır; geri dönüş kolay kalır.
- Elenen: temiz şema ve veri taşıma. Müşteri müşteri geçiş ve kolay geri dönüş kaybolurdu.

**K3. Go tarafında geliştirme?**
- **Karar (23 Aralık 2026):** Go geliştirmesi durmaz, alan dondurma da yok. Rust tarafı değişiklikleri takip eder (bölüm 6).
- Elenenler: alan alan dondurma (benim önerimdi) ve tam dondurma.

**K4. Test verisi?**
- **Karar (23 Aralık 2026):** Canlı veritabanına bağlanılmaz. Yerel `booking_engine` veritabanından alınan, bu projeye ait bir yedek kullanılır.
- Elenen: üretim yedeğinden test kopyası. Karşılığında tam büyüklükte hız ve eşleme kanıtı yok.

**K5. Arayüz?** (Faz 5'ten önce)
- **A (önerim):** Mevcut dosyalar aynen. Yaklaşık 31 bin satır çalışan arayüz ve testleri korunur.
- B: Inertia + React ile baştan. Laravel'in alıştığı yol, ama ayrı bir proje büyüklüğünde.

**K6. Teklif deposu?** (Faz 8'den önce)
- Büyüme için iki sınır var: tek sunucunun belleği ve teklifler süreç belleğinde kaldığı sürece ikinci bir sunucunun açılamaması. Yeni düzen birincisini yaklaşık 3,5 kat öteliyor, ikincisini ancak ortak depo kaldırır.
- **A (önerim):** Önce bellek, sonra Postgres'te hafif bir tablo. Yeni altyapı gerekmez.
- B: Redis. Hızlı, ama yeni bir bağımlılık; raporlar şimdilik önermiyor.

**K8. Hatalı istekte dönen açıklama metni?** (Faz 3'ten önce)
- Partner yanlış tipte bir alan gönderirse Go'nun cevabında Go kodundaki tip adları geçiyor (`json: cannot unmarshal array into Go value of type …`).
- **A (önerim):** HTTP kodu, hata kodu ve hangi isteğin kabul edildiği aynı kalır; bu açıklama metni değişir.
- B: Metinler de birebir taşınır. Rust tarafında Go tip adlarının elle tutulan bir listesi gerekir.

**K7. Repo dili?**
- **A (önerim):** Bugünkü gibi, repodaki her şey İngilizce. Bu yol haritası istisna.
- B: Dokümanlar Türkçe.

## 11. Süre

Analiz belgesi bu işi insan ekibi için 24–38 mühendis-ay olarak tahmin etmişti. Taşınacak kodun tamamı 23–25 Aralık 2026 arasında yazıldı ve Go ile karşılaştırıldı: testler hariç yaklaşık 95 bin satır Rust. Karşılığı Go'da 138 bin satırdı; tedarikçi kütüphanesi (22 bin satır) buraya alınmadı.

Bundan sonra takvimi belirleyecekler: senin incelemen ve kararların, tedarikçi servisi (S14), canlının yedeği (S3) ve her geçişten sonraki izleme süresi.

## 12. Dayanaklar ve doğrulanmayanlar

**Okuduklarım:** Laravel for Rust dokümanı ve 0.5.0 kaynak kodu; analiz belgesinin genel bakışı, bütün Rust'a geçiş notları, 17. ve 22. bölümler; Go reposunun CLAUDE.md dosyası; masaüstündeki performans ve mimari raporlarının özeti; Go reposunun kural, kod haritası ve dağıtım belgelerinin özeti. Analiz belgesinin geri kalan bölümlerini satır satır okumadım; taşırken kaynak olarak Go kodunun kendisini aldım.

**Çalıştırarak denediklerim:** kurulum, iskeletin açılması, kendi testleri, bellek karşılaştırması ve bölüm 7'deki deneyler.

**Deneylerin sınırları:**
- Canlı veritabanına bağlanmadım. Şema, Go dosyalarının boş bir veritabanındaki sonucuyla ve yerel veritabanıyla karşılaştırıldı. Yerelde, birleştirilmemiş iki taslaktan kalma bir tablo ve bir sütun çıktı; kopyadan kaldırıldı. Canlıda da böyle bir fark varsa başlangıç işareti konmaz ve hiçbir şey değişmez; o zaman farkı sizin göndereceğiniz bir şema dökümüyle çözeriz.
- Kredi deneyinde Go'nun kendi fonksiyonları çalıştı, Rust tarafında yalnız kredi kontrolü ve kilit vardı. Retail rezervasyonunun tamamı Faz 5'te taşındı ve ayrıca karşılaştırıldı.
- Traefik deneyinde iki sistemin yerine aynı test programının iki kopyası kullanıldı. Üretimdeki Traefik'in sürümü ve ayarı farklı olabilir.
- Framework'le ilgili diğer sonuçlar doküman ve kaynak kod okumasıdır.

**Eşlemede bilerek bırakılan tek fark:** dünyanın tam karşılıklı iki noktasında Go'nun mesafe hesabı bazen geçersiz bir sayı veriyor ve aynı adlı iki oteli "100 metre yakında" sayıyor. Bu bir Go hatası; Rust gerçek mesafeyi hesaplıyor.

**Kodda kendim kontrol ettiklerim:** operatör iptalinin retail defterine yazması, retail işlerinin host ayarına bağlı olması, aramanın harita önbelleğine yazması ve rezervasyon çağrısının bugünkü `main`'deki durumu.

**Hâlâ bilinmeyenler:** canlıyla ilgili, yalnız canlıya bakarak ya da sizden öğrenilebilecek birkaç bilgi. Hiçbiri yazımı durdurmadı, ilk müşteri geçmeden önce cevaplanmalı. Liste [SORULAR.md](SORULAR.md) dosyasında, 5. tabloda.
