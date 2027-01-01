use std::sync::atomic::{AtomicU8, Ordering};

use windows::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En = 0,
    Tr = 1,
}

static CURRENT_LANG: AtomicU8 = AtomicU8::new(Lang::En as u8);

/// Detects Windows display language (`LANG_TURKISH = 0x1F`).
pub fn detect_system_lang() -> Lang {
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    if (lang_id & 0x03FF) == 0x001F {
        Lang::Tr
    } else {
        Lang::En
    }
}

pub fn init_from_system() {
    let lang = match std::env::var("RUSTPLORER_LANG") {
        Ok(val) => match val.trim().to_ascii_lowercase().as_str() {
            "en" => Lang::En,
            "tr" => Lang::Tr,
            _ => detect_system_lang(),
        },
        Err(_) => detect_system_lang(),
    };
    CURRENT_LANG.store(lang as u8, Ordering::Relaxed);
}

#[inline]
pub fn current() -> Lang {
    if CURRENT_LANG.load(Ordering::Relaxed) == Lang::Tr as u8 {
        Lang::Tr
    } else {
        Lang::En
    }
}

#[inline]
pub fn is_tr() -> bool {
    current() == Lang::Tr
}

/// Translates known English UI strings into the active Windows display language.
pub fn t(en: &'static str) -> &'static str {
    if !is_tr() {
        return en;
    }
    match en {
        // Locations & Sidebar
        "Home" => "Giriş",
        "Gallery" => "Galeri",
        "This PC" => "Bu Bilgisayar",
        "Network" => "Ağ",
        "Desktop" => "Masaüstü",
        "Downloads" => "İndirilenler",
        "Documents" => "Belgeler",
        "Pictures" => "Resimler",
        "Music" => "Müzikler",
        "Videos" => "Videolar",
        "Quick access" => "Hızlı erişim",
        "Pinned folder" => "Sabitlenmiş klasör",
        "Devices and drives" => "Cihazlar ve sürücüler",
        "Local Disk" => "Yerel Disk",
        "Removable Disk" => "Çıkarılabilir Disk",
        "Network Drive" => "Ağ Sürücüsü",
        "CD Drive" => "CD Sürücüsü",

        // Command bar & Menus
        "New" => "Yeni",
        "Sort" => "Sırala",
        "View" => "Görünüm",
        "Filter" => "Filtre",
        "Details" => "Ayrıntılar",
        "Search" => "Ara",
        "Cut" => "Kes",
        "Copy" => "Kopyala",
        "Paste" => "Yapıştır",
        "Rename" => "Yeniden adlandır",
        "Share" => "Paylaş",
        "Delete" => "Sil",

        // Columns & Sort/View/Filter/More menus
        "Name" => "Ad",
        "Date modified" => "Değiştirme tarihi",
        "Date created" => "Oluşturma tarihi",
        "Type" => "Tür",
        "Size" => "Boyut",
        "Extension" => "Uzantı",
        "Ascending" => "Artan",
        "Descending" => "Azalan",
        "Group by Date modified" => "Gruplandır: Değiştirme tarihi",
        "Extra large icons" => "Çok büyük simgeler",
        "Large icons" => "Büyük simgeler",
        "Medium icons" => "Orta boyutlu simgeler",
        "Small icons" => "Küçük simgeler",
        "List" => "Liste",
        "Tiles" => "Döşemeler",
        "Content" => "İçerik",
        "Details pane" => "Ayrıntılar bölmesi",
        "Hidden items" => "Gizli öğeler",
        "All items" => "Tüm öğeler",
        "Folders only" => "Yalnızca klasörler",
        "Images" => "Resimler",
        "Source code" => "Kaynak kodu",
        "Large files (>10 MB)" => "Büyük dosyalar (>10 MB)",
        "Select all" => "Tümünü seç",
        "Select none" => "Seçimi kaldır",
        "Invert selection" => "Seçimi tersine çevir",
        "Options" => "Seçenekler",

        // Date Groups
        "Today" => "Bugün",
        "Yesterday" => "Dün",
        "Earlier this week" => "Bu haftanın başlarında",
        "Last week" => "Geçen hafta",
        "Earlier this month" => "Bu ayın başlarında",
        "Earlier this year" => "Bu yılın başlarında",
        "A long time ago" => "Uzun zaman önce",

        // Context Menu
        "Open" => "Aç",
        "Open in new tab" => "Yeni sekmede aç",
        "Pin to Quick access" => "Hızlı erişime sabitle",
        "Unpin from Quick access" => "Hızlı erişimden kaldır",
        "Copy as path" => "Yol olarak kopyala",
        "Properties" => "Özellikler",
        "Show more options" => "Daha fazla seçenek göster",
        "Refresh" => "Yenile",
        "New folder" => "Yeni klasör",
        "New text document" => "Yeni metin belgesi",
        "Folder" => "Klasör",
        "Shortcut" => "Kısayol",

        // Network
        "Network discovery may be turned off on this network (e.g. Public Wi-Fi). Other computers and devices may not be visible." =>
            "Bu ağda (ör. Ortak Wi-Fi) ağ bulma kapalı olabilir. Diğer bilgisayarlar ve cihazlar görünmeyebilir.",
        "Sharing settings" => "Paylaşım ayarları",
        "Map network drive" => "Ağ sürücüsüne bağlan",
        "Disconnect drive" => "Bağlantıyı kes",
        "Disconnect network drive" => "Ağ sürücüsü bağlantısını kes",
        "Add network location" => "Ağ konumu ekle",
        "Connect \\\\server" => "\\\\sunucu bağlan",
        "Sharing Center" => "Paylaşım Merkezi",
        "Searching network..." => "Ağ taranıyor...",
        "Computer" => "Bilgisayar",
        "Media Devices" => "Medya Cihazları",
        "Network Infrastructure" => "Ağ Altyapısı",
        "Network locations" => "Ağ konumları",
        "Network items" => "Ağ öğeleri",
        "Server" => "Sunucu",
        "Shared folders" => "Paylaşılan klasörler",
        "Shared folder" => "Paylaşılan klasör",
        "This computer" => "Bu bilgisayar",
        "Mapped network drive" => "Eşlenmiş ağ sürücüsü",
        "Network location" => "Ağ konumu",
        "Network device" => "Ağ cihazı",
        "Media device" => "Medya cihazı",
        "Network infrastructure" => "Ağ altyapısı",

        // Details pane & empty states
        "Location" => "Konum",
        "Attributes" => "Öznitelikler",
        "Read-only" => "Salt okunur",
        "Hidden" => "Gizli",
        "Total size" => "Toplam boyut",
        "Pinned folders" => "Sabitlenmiş klasörler",
        "Drives" => "Sürücüler",
        "Items" => "Öğeler",
        "Path" => "Yol",
        "Photos & images" => "Fotoğraflar ve resimler",
        "Select an item to view its details." => "Ayrıntılarını görmek için bir öğe seçin.",
        "This folder is empty." => "Bu klasör boş.",
        "No items match your search." => "Aramanızla eşleşen öğe bulunamadı.",
        "No photos found in Pictures." => "Resimler klasöründe fotoğraf bulunamadı.",

        // File types
        "File folder" => "Dosya klasörü",
        "File" => "Dosya",
        "Text Document" => "Metin Belgesi",
        "Markdown File" => "Markdown Dosyası",
        "Rich Text Document" => "Zengin Metin Belgesi",
        "PDF Document" => "PDF Belgesi",
        "Word Document" => "Word Belgesi",
        "Spreadsheet" => "Elektronik Tablo",
        "Presentation" => "Sunu",
        "PNG File" => "PNG Dosyası",
        "JPEG File" => "JPEG Dosyası",
        "Bitmap Image" => "Bit Eşlem Resmi",
        "GIF File" => "GIF Dosyası",
        "WebP Image" => "WebP Resmi",
        "SVG Vector" => "SVG Vektör",
        "Icon File" => "Simge Dosyası",
        "Application" => "Uygulama",
        "Application extension" => "Uygulama uzantısı",
        "Installer Package" => "Yükleyici Paketi",
        "Script File" => "Betik Dosyası",
        "Portable device" => "Taşınabilir cihaz",

        // Search Options strip
        "Subfolders" => "Alt klasörler",
        "On" => "Açık",
        "Off" => "Kapalı",
        "Kind" => "Tür",
        "All" => "Tümü",
        "Folders" => "Klasörler",
        "Any" => "Herhangi",
        "Date" => "Tarih",
        "This week" => "Bu hafta",
        "This month" => "Bu ay",
        "This folder" => "Bu klasör",
        "Files" => "Dosyalar",
        "System" => "Sistem",
        "System files" => "Sistem dosyaları",
        "File name extensions" => "Dosya adı uzantıları",
        "Protected OS files" => "Korunan sistem dosyaları",
        "Dimensions" => "Boyutlar",
        "Resolution" => "Çözünürlük",
        "Frame rate" => "Kare hızı",
        "Favorites" => "Favoriler",
        "Shared" => "Paylaşılanlar",
        "Pin favorite files here to access them quickly." =>
            "Hızlı erişmek için sık kullandığınız dosyaları buraya sabitleyin.",
        "No shared files or folders found." => "Paylaşılan dosya veya klasör bulunamadı.",
        "Add to Favorites" => "Favorilere ekle",
        "Remove from Favorites" => "Favorilerden kaldır",
        "Open with..." => "Birlikte aç...",
        "Open in new window" => "Yeni pencerede aç",
        "Open in Terminal" => "Terminalde aç",
        "Compress to ZIP file" => "ZIP dosyasına sıkıştır",
        "Format..." => "Biçimlendir...",
        "Eject" => "Çıkar",
        "File system" => "Dosya sistemi",
        "Free space" => "Boş alan",
        "Used space" => "Kullanılan alan",
        "Total capacity" => "Toplam kapasite",
        "Dual pane" => "Çift panel",
        "Extract here" => "Buraya çıkart",
        "Extract to folder" => "Klasöre çıkart",
        "Open in VS Code" => "VS Code ile aç",
        "Calculate hashes" => "Hash hesapla (MD5 / SHA)",
        "Calculating..." => "Hesaplanıyor...",
        "Copied!" => "Kopyalandı!",
        "Searching..." => "Aranıyor...",
        "Quick Look" => "Hızlı Önizleme",
        "Press Space or Esc to close" => "Kapatmak için Boşluk veya Esc'ye basın",
        "files" => "dosya",
        "folders" => "klasör",
        "Quit completely" => "Tamamen kapat",
        "Tags" => "Etiketler",
        "Add tag" => "Etiket ekle",
        "Change color" => "Rengi değiştir",
        "Rename tag" => "Etiketi yeniden adlandır",
        "Remove tag" => "Etiketi kaldır",
        "Reset default tags" => "Varsayılan renkleri sıfırla",
        "No items with this tag" => "Bu renkte etiketlenmiş öğe yok",
        "Red" => "Kırmızı",
        "Orange" => "Turuncu",
        "Green" => "Yeşil",
        "Blue" => "Mavi",
        "Yellow" => "Sarı",
        "Purple" => "Mor",
        "Pink" => "Pembe",
        "Gray" => "Gri",
        "Recycle Bin" => "Geri Dönüşüm Kutusu",
        "Empty Recycle Bin" => "Geri Dönüşüm Kutusunu Boşalt",
        "Manage" => "Yönet",
        "Expand" => "Genişlet",
        "Collapse" => "Daralt",
        "Run as administrator" => "Yönetici olarak çalıştır",
        "Checking for updates..." => "Güncellemeler kontrol ediliyor...",
        "Up to date" => "Güncel",
        "Update check failed" => "Güncelleme kontrol edilemedi",
        "Update ready" => "Güncelleme hazır",
        "Rustplorer Update Ready" => "Rustplorer Güncellemesi Hazır",
        "Open Rustplorer windows will close and restart to install this update." => "Bu güncellemeyi yüklemek için açık Rustplorer pencereleri kapatılıp yeniden başlatılacak.",
        "Update now" => "Şimdi Güncelle",
        "Later" => "Sonra",
        "Updated" => "Güncellendi",
        "Restore Windows Explorer" => "Windows Gezgini'ne Dön",
        "Windows 11 File Explorer will be restored as the default file manager and Rustplorer will close." => "Varsayılan dosya gezgini olarak Windows 11 Dosya Gezgini'ne geri dönülecek ve Rustplorer kapatılacak.",
        "Restore" => "Geri Dön",
        "Cancel" => "İptal",
        "Check for updates" => "Güncellemeleri kontrol et",
        "Restore default Windows Explorer" => "Varsayılan Windows Gezgini'ne dön",
        "Empty bin" => "Çöp kutusunu boşalt",
        "Restore items" => "Geri yükle",
        "Open file location" => "Dosya konumunu aç",

        _ => en,
    }
}

/// Translates dynamic folder names (Desktop, Downloads, etc.) for display in sidebar & Home cards.
pub fn t_folder_name(en: &str) -> String {
    match en {
        "Desktop" => t("Desktop").to_string(),
        "Downloads" => t("Downloads").to_string(),
        "Documents" => t("Documents").to_string(),
        "Pictures" => t("Pictures").to_string(),
        "Music" => t("Music").to_string(),
        "Videos" => t("Videos").to_string(),
        "Local Disk" => t("Local Disk").to_string(),
        "Removable Disk" => t("Removable Disk").to_string(),
        "Network Drive" => t("Network Drive").to_string(),
        "CD Drive" => t("CD Drive").to_string(),
        other => other.to_string(),
    }
}
