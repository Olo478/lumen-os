# Lumen OS

Минималистичная операционная система: ядро Linux, а весь пользовательский интерфейс
(рабочий стол в стиле macOS, ярлыки, Launchpad, файловый менеджер, блокнот,
браузер с реальной загрузкой сайтов по HTTP/HTTPS через встроенный curl, центр
обновлений, диспетчер задач, центр совместимости .deb/.exe со встроенным Wine 10.19,
настройки сети и Wi‑Fi, смена обоев, лаунчер Minecraft, инициализация) написан на
Rust и работает напрямую с framebuffer (`/dev/fb0`) и evdev (`/dev/input/event*`) —
без X11, Wayland и сторонних библиотек.

Готовый образ: **`out/lumen-os-1.4.16.iso`** (и его копия `out/lumen-os.iso`; 388,8 МБ, 388 771 840 байт, SHA-256 `3F12F1C9217A13541F7A43A0B6A247A09BF5DD069BC63D369FACCE2C81CD5662`; Lumen OS 1.4.16 — исправлены паника при загрузке после обновления из центра (в пакете обновления `/init` снова исполняемый, 0755; установщик обновлений принудительно выставляет +x для `/init`) и загрузка с диска после BIOS-установки (ext4 создаётся без 64-битных дескрипторов групп `^64bit`, которые не читает syslinux 6.04, — ошибка «Failed to load ldlinux.c32» устранена; `/boot` создаётся до копирования системы); в 1.4.15 — рабочий стол без виджетов: всё место отдано ярлыкам; ярлыки приложений и файлов создаются из меню-логотипа («Создать ярлык»), правым кликом по пустому рабочему столу и кнопкой «Создать ярлык» в «Файлах», открываются двойным кликом (приложение, папка, HTML, .deb, .exe через Wine), удаляются через правый клик по ярлыку («Открыть» / «Удалить ярлык»); Steam: после загрузки `SteamSetup.exe` установщик запускается автоматически в Wine (окно мастера установки открывается само), установленный Steam (`steam.exe` в префиксе Wine) подхватывается в библиотеку, кнопка «Открыть Steam»; в 1.4.14 — графика OpenGL/Vulkan/WebGL, Steam и JavaScript/TypeScript в браузере; в 1.4.13 — браузер: исправлена ошибка «Поток загрузки завершился неожиданно» (`timesync::sync` больше не вызывает `println!`, сообщения через `klog`, поток загрузки обёрнут в `catch_unwind`); в 1.4.12 — синхронизация часов (NTP и HTTP Date) при ошибке TLS «certificate is not yet valid»; в 1.4.11 — Wi‑Fi: криптомодули `ccm`, `ctr`, `gcm`, `cmac`, `ghash-generic`, `gf128mul`, `aes_ti` (исправлен `nl80211: set_key failed: err=-2`); в 1.4.10 — Wi‑Fi: разбор сбоя после M4; в 1.4.9–1.4.6 — Wi‑Fi: перебор точек и стратегий защиты (WPA2‑PSK/PMF/SAE/H2E), декодирование кириллических SSID, `iw reg set RU`; поддержка UEFI (BIOS/CSM ISOLINUX + UEFI GRUB в ISO, установщик в UEFI делает GPT + FAT32 ESP + GRUB); USB‑ввод на реальном железе (xHCI/EHCI/OHCI/UHCI, HID, пересканирование `/dev/input`); в комплекте программа «Установить Lumen OS на диск» и проводник в духе Проводника Windows; канал обновлений `https://github.com/Olo478/lumen-os/releases/latest/download/lumen-update.txt`; плавный интерфейс, центр обновлений «как в Windows» без поля сервера; проверено в VMware Workstation Pro (BIOS и UEFI) и QEMU (BIOS; OVMF); Wine/Xvfb, `vmhgfs-fuse`, сетевые и Wi‑Fi драйверы с прошивками, `curl` и CA‑сертификаты, e2fsprogs/dosfstools/syslinux/GRUB для установки входят в образ).

![Рабочий стол](docs/screenshots/08-macos-desktop.png)

## Что внутри

| Компонент | Где | Описание |
|---|---|---|
| Ядро | Alpine `linux-lts` 6.18.71 | Ядро Linux + выбранные модули (214 шт.): DRM (bochs для QEMU, vmwgfx для VMware, vboxvideo для VirtualBox), evdev, psmouse, virtio_blk, vfat, fuse, vmw_vmci, сетевые карты (e1000/e1000e/vmxnet3/virtio_net, `af_packet`) и Wi‑Fi (`cfg80211`, `mac80211`, `iwlwifi`, `rtw88`/`rtw89`, `mt76`, `ath10k`/`ath11k`/`ath9k`, `brcmfmac`, `rtl8xxxu` и др.) и криптомодули для `mac80211` (`ccm`, `ctr`, `gcm`, `cmac`, `ghash_generic`, `gf128mul`, `aes_ti`) |
| `lumen-init` | `crates/lumen-init` | PID 1: монтирует proc/sys/devtmpfs/tmpfs, загружает модули, ждёт `/dev/fb0`; монтирует данные (`/mnt/data` из QEMU-диска и общие папки VMware в `/mnt/hgfs`), применяет сохранённые центром обновлений пакеты (`.lumen-update/<версия>.tar.gz`) поверх rootfs и догружает новые модули из обновлённого `modules.order` до запуска оболочки, поднимает проводную сеть по DHCP (`udhcpc`) и при сбитых часах синхронизирует время по NTP, запускает оболочку |
| `lumen-ui` | `crates/lumen-ui` | Framebuffer (`mmap /dev/fb0`), программный рендерер (скругления со сглаживанием, градиенты, свечение), растровые шрифты DejaVu, ввод evdev, таймер `TimerFd` 60 Гц |
| Плавность | `lumen-ui/{gfx,font,input}.rs`, `lumen-shell/src/desktop.rs`, `main.rs` | Кадр по таймеру 60 Гц; бюджет полной перерисовки 16 мс; быстрый целочисленный рендер скруглений/глифов; курсор движется с экспоненциальным сглаживанием и выводится быстрым путём (`present_region`, без полной перерисовки); окна открываются/сворачиваются/разворачиваются с ease-out анимациями (170–210 мс); док плавно масштабирует иконки; прокрутка в «Файлах» и браузере инерционная; в serial-логе раз в 4 с `perf: fps=… draw=…ms present=…ms cursor=…` |
| `lumen-shell` | `crates/lumen-shell` | Рабочий стол в стиле macOS: стеклянная верхняя панель (меню-логотип, имя активного приложения, часы, РУ/EN, питание), док с увеличением иконок, Launchpad, ярлыки на рабочем столе (`/home/user/Desktop/*.shortcut`: приложения и файлы; создание из меню-логотипа «Создать ярлык», правым кликом по столу и кнопкой «Создать ярлык» в «Файлах»; открытие двойным кликом; удаление через правый клик), окна со скруглениями и кнопками закрыть/свернуть/развернуть |
| Файлы | `crates/lumen-shell/src/apps/files.rs` | Проводник в духе Проводника Windows: сайдбар «Быстрый доступ» (Рабочий стол, Загрузки, Документы, Изображения, Главная, Общие папки) и «Этот компьютер» с плитками дисков (занятость, размер, ФС), таблица «Имя / Дата изменения / Тип / Размер» с сортировкой, панель сведений, плавная прокрутка; двойной клик — вход в папку, открытие txt/md в Блокноте, html в Браузере, .deb/.exe в Центре совместимости; кнопка «Создать ярлык» в тулбаре создаёт ярлык выбранного файла или папки на рабочем столе |
| Установщик | `crates/lumen-shell/src/apps/installer.rs`, `scripts/build.py` | Программа «Установить Lumen OS на диск» (иконка в доке): выбор целевого диска из `/sys/block` (модель, размер, текущее содержимое), предупреждение, что все данные на диске будут удалены, обязательная галочка согласия, красный экран подтверждения, прогресс, финал «Установка завершена» и кнопка «Перезагрузиться». Режим определяется автоматически по `/sys/firmware/efi`: **BIOS** — MBR + ext4 (`LUMEN_ROOT`) + extlinux, загрузка через `/boot/extlinux.conf`; **UEFI** — GPT (защитный MBR, основной и резервный заголовки), раздел 1 FAT32 ESP 64 МиБ (`LUMEN_ESP`), раздел 2 ext4 (`LUMEN_ROOT`), копирование системы, GRUB (`EFI/BOOT/BOOTX64.EFI`), ядро, мини-initrd и `/boot/grub/grub.cfg` на ESP (root=… — раздел системы). На время установки источником служит live-система из ОЗУ |
| Загрузка BIOS/UEFI | `scripts/build.py`, `tools/grub`, `tools/syslinux` | ISO: El Torito BIOS (ISOLINUX) + El Torito EFI (FAT12-образ `boot/grub/efi.img` с GRUB standalone, встроенная конфигурация ищет том по метке `LUMEN_OS`) и `/boot/grub/grub.cfg` на ISO9660; в параметрах ядра `fbcon=nodefer` — чтобы DRM-драйвер сразу переключил режим 1280×800 под UEFI; загрузка с установленного диска: BIOS — extlinux → `/boot/initrd-disk.cpio.gz`; UEFI — ESP с GRUB (метка `LUMEN_ESP`) → `/boot/vmlinuz` + `/boot/initrd-disk.cpio.gz` → ext4 root по `root=` |
| USB-ввод и накопители | `scripts/prepare_modules.py`, `crates/lumen-ui/src/input.rs`, `crates/lumen-shell/src/main.rs` | Драйверы контроллеров `xhci_hcd`, `xhci_pci`, `ehci_hcd`, `ehci_pci`, `ohci_hcd`, `ohci_pci`, `uhci_hcd`; HID `hid`, `hid_generic`, `usbhid` (USB-мыши и клавиатуры); накопители `usb_storage`, `uas` (+ `sd_mod`); оболочка раз в секунду пересканирует `/dev/input`, добавляет новые мыши/клавиатуры (поздний старт USB-устройств, горячее подключение) и убирает отключённые; в serial-логе `input devices: keyboard=… mouse=… mice=…` при старте и при изменении |
| Блокнот | `crates/lumen-shell/src/apps/notepad.rs` | Создание/редактирование/сохранение, перенос слов, диалоги «Открыть»/«Сохранить как», Ctrl+S/O/N |
| Minecraft Launcher | `crates/lumen-shell/src/apps/minecraft.rs` | Путь к Java и проверка версии, каталог игры, выбор версии/профиля, сборка classpath по `version.json`, нативы, запуск Java |
| Браузер | `crates/lumen-shell/src/apps/browser.rs` | Реальная загрузка `http://` и `https://` через встроенный `/usr/bin/curl` в фоновом потоке (редиректы, сжатие, HTTPS с `ca-certificates-bundle`, до 25 с и 5 МБ); собственный HTML-рендерер (h1–h6, абзацы, списки, цитаты, `<pre>`-код, ссылки `<a href>`, `img alt`), пропуск script/style/комментариев, HTML-сущности, страница ошибки с подсказкой; адресная строка с выделением адреса при клике, Назад/Вперёд/Обновить, история, прокрутка; встроенные страницы `lumen://start`, `lumen://guide`, `lumen://compat` и локальные `file:///…html` |
| Центр обновлений | `crates/lumen-shell/src/apps/updater.rs`, `scripts/make_update.py` | Как в Windows: без поля сервера — источник встроен (`/etc/lumen-update.conf`, `server=https://github.com/Olo478/lumen-os/releases/latest/download/lumen-update.txt`, переопределяется `LUMEN_UPDATE_URL`); версия из `/etc/lumen-version` (1.4.5); автопроверка при открытии и в фоне каждые 360 мин (фазы Checking / UpToDate / Available / Downloading / Verifying / Installing / Installed / Error); кнопки «Проверить обновления», «Скачать и установить», «Перезагрузить сейчас»/«Позже», «Повторить установку»; карточка «Доступно обновление» с заметками; загрузка пакета `.tar.gz` с прогрессом (до 100 МБ, 10 мин); проверка SHA-256 (`busybox sha256sum`) и размера; атомарная установка файлов поверх `/` через rename; журнал обновлений (`history.txt` в хранилище) и путь хранилища в подвале окна; пакет сохраняется в `.lumen-update` на `/mnt/data` или в первой общей папке VMware, fallback в `/tmp`; `lumen-init` применяет сохранённые обновления при следующей загрузке |
| Диспетчер задач | `crates/lumen-shell/src/apps/taskmgr.rs` | Процессы из `/proc` (PID, имя, команда, состояние, ЦП %, память RSS), сводка ЦП/памяти/аптайма, автообновление раз в секунду, «Завершить процесс» (SIGTERM), выбор мышью/стрелками, Delete |
| Центр совместимости | `crates/lumen-shell/src/apps/compat.rs` | Установка .deb (ar-разбор, `control.tar`/`data.tar` gz/xz/bz2 через `/bin/busybox`, `.desktop` Exec, запуск установленных через `busybox sh -c`, журнал), просмотр PE-заголовка .exe (MZ/PE, PE32/PE32+, архитектура, подсистема, DLL/.NET, хэш) и **запуск .exe через встроенный Wine 10.19** (кнопка «Запустить в Wine») |
| Wine и Xvfb | `crates/lumen-shell/src/apps/wine.rs` | Запуск Windows-программ через Wine 10.19 (Alpine, musl) на собственном Xvfb :99 (800×600×24): кадр читается из XWD-файла framebuffer, ввод передаётся через расширение XTEST минимальным X11-клиентом; окно Wine выводится как окно Lumen («Wine — notepad.exe») |
| Общие папки VMware | `scripts/fetch_vmtools.py`, `tools/vmtools-apks` | `open-vm-tools-hgfs` 13.0.0 (`vmhgfs-fuse` + `libhgfs`/`libvmtools`/`libfuse3`/`glib`, 13 apk ≈3,5 МБ) и модули ядра `fuse`, `vmw_vmci`; `lumen-init` монтирует все папки, включённые в настройках ВМ, в `/mnt/hgfs`; в «Файлах» — пункт «Общие папки» |
| Настройки | `crates/lumen-shell/src/apps/settings.rs`, `apps/net.rs` | Вкладки «Сеть» (состояние `eth0`/`wlan0`: линк, IP/маска, шлюз, DNS, MAC; DHCP или статический адрес; кнопка «Проверить связь» — ping шлюза и 1.1.1.1), «Wi‑Fi» (поиск сетей через `iw`, выбор SSID, пароль WPA2, подключение `wpa_supplicant` + DHCP, отключение) и «Обои» |
| Обои рабочего стола | `crates/lumen-shell/src/wallpaper.rs` | 6 встроенных градиентных тем (Закат, Океан, Лес, Ночь, Рассвет, Графит); выбор в «Настройках» применяется сразу (кэш фона перестраивается) |
| Сеть и Wi‑Fi | `scripts/fetch_net.py`, `scripts/fetch_iwlfw.py`, `tools/net-apks`, `tools/iwlwifi-fw` | `wpa_supplicant` 2.11 (`/sbin/wpa_supplicant`), `iw` 6.17 (`/usr/sbin/iw`), `wireless-regdb`, прошивки rtw88/rtw89/rtlwifi/ath10k/ath9k_htc и компактный набор iwlwifi (29 файлов, 7,5 МБ); `curl` 8.23.0-r0, `libcurl`, `ca-certificates-bundle` (корневой сертификат `/etc/ssl/certs/ca-certificates.crt`) и зависимости (всего 23 apk, 22,3 МБ) для загрузки страниц браузером; в busybox добавлены апплеты `udhcpc`, `ip`, `ifconfig`, `route`, `ping`, `nslookup` |
| busybox | `minirootfs.tar.gz` | `/bin/busybox` + ссылки (`sh`, `tar`, `xzcat`, `unxz`, `gunzip`, `ar`, `awk`, `ps`, `date`, `sha256sum`, …) для распаковки .deb, запуска скриптов и проверки SHA-256 обновлений |
| Java | `openjdk17-jre-headless` из Alpine | JRE 17 для musl внутри initramfs: `/usr/lib/jvm/java-17-openjdk/bin/java` |
| Сборка и тесты | `scripts/` | `gen_fonts.py`, `prepare_modules.py`, `fetch_wine.py`, `fetch_vmtools.py`, `fetch_net.py`, `fetch_iwlfw.py`, `build.py`, `make_update.py` (пакет обновления и манифест), `run_qemu.py`, `vmctl.py`, `vmact.py`, `vmware_vnc.py`, `vm_bisect.py`; входы сборки: `tools/disk-apks` (e2fsprogs, dosfstools — `mkfs.fat`, syslinux — `extlinux`/`mbr.bin`) и `tools/grub` (GRUB EFI для UEFI, см. `tools/grub/README.txt`); в образе — демо-файлы `Documents/index.html`, `Downloads/lumen-hello_1.0.0_all.deb`, `Desktop/hello.exe`, `Desktop/notepad.exe` |

## Архитектура: почему так

Рассматривались два пути:

1. **Собственное учебное ядро на Rust** (как в учебниках по osdev). Отброшено:
   драйверы PS/2-мыши, VGA/DRM-framebuffer, virtio-диска, файловых систем и
   загрузка ISO потребовали бы месяцев, и получился бы прототип без приложений.
2. **Ядро Linux + полностью Rust-окружение** (выбрано). Ядро даёт проверенные
   драйверы и загрузку с ISO, а вся «своя ОС» — от PID 1 до рабочего стола и
   приложений — написана на Rust, статически слинкована с musl и упакована в
   initramfs. Это честно соответствует требованию «ядро/оболочка/приложения на Rust»
   в той части, которую реально можно поддерживать: свой init, свой GUI-стек,
   свои приложения, без X11/Wayland/GTK/Qt.

Загрузка: ISOLINUX (El Torito, BIOS) → `vmlinuz` → `initramfs.cpio.gz` (корневая
ФС в ОЗУ) → `/init` → `/bin/lumen-shell`.

GUI: собственный рендерер пишет кадр `1280×800×32` в буфер и копирует его в
`/dev/fb0` (bochs-drm, `-vga std`). Вывод оптимизирован: в видеопамять попадают
только изменившиеся строки (diff-present по сцене), а курсор перерисовывается
отдельно, без полной перерисовки кадра. Мышь и клавиатура читаются из evdev;
поддерживаются раскладки РУ/ЙЦУКЕН и EN, CapsLock, Shift, Ctrl-сочетания.

Wine: `lumen-shell` при первом запуске .exe стартует `/usr/bin/Xvfb :99` с
виртуальным экраном 800×600×24 и файловым framebuffer (`-fbdir /tmp/xvfb`),
затем `/usr/bin/wine64 explorer /desktop=Lumen,800x600 <exe>` в отдельном
WINEPREFIX `/home/user/.wine`. Кадр читается из `Xvfb_screen0` (XWD: пиксели —
последние `bytes_per_line × height` байт файла), ввод передаётся XTEST-командами
по Unix-сокету X11. Закрытие окна Wine останавливает процесс (`wineserver -k`).

## Структура проекта

```
lumen-os/
├── Cargo.toml                  # workspace
├── .cargo/config.toml          # линкер rust-lld для x86_64-unknown-linux-musl
├── crates/
│   ├── lumen-ui/               # fb, gfx, font, input
│   ├── lumen-init/             # PID 1
│   └── lumen-shell/            # рабочий стол, wallpaper.rs + apps/{files,notepad,minecraft,browser,steam,taskmgr,compat,wine,graphics,installer,settings,net,updater}.rs
├── assets/
│   ├── fonts/                  # DejaVu (OFL/Bitstream Vera)
│   └── font_*.bin              # сгенерированные атласы глифов
├── scripts/
│   ├── gen_fonts.py            # растрирование шрифтов (нужен Pillow)
│   ├── prepare_modules.py      # выбор модулей ядра и зависимостей из linux-lts.apk
│   ├── fetch_wine.py           # загрузка apk Wine 10.19 + Xvfb в tools/wine-apks
│   ├── fetch_vmtools.py        # загрузка open-vm-tools-hgfs в tools/vmtools-apks
│   ├── fetch_net.py            # загрузка wpa_supplicant, iw, wireless-regdb, прошивок Wi-Fi, curl и CA-сертификатов
│   ├── fetch_iwlfw.py          # компактный набор прошивок Intel iwlwifi
│   ├── build.py                # rootfs + initramfs + ISO (главная команда сборки)
│   ├── make_update.py          # пакет обновления .tar.gz + манифест lumen-update.txt
│   ├── run_qemu.py             # запуск ISO в QEMU (окно/headless)
│   ├── vmctl.py / vmact.py     # управление QEMU через HMP-монитор (тесты, скриншоты)
│   └── inspect_elf / ...       # (вспомогательные)
├── staging/                    # промежуточные файлы (iso/, rootfs, serial.log)
├── out/lumen-os.iso            # готовый образ
└── docs/screenshots/           # скриншоты (QEMU/VMware)
```

## Как пересобрать

Всё уже установлено в этом окружении:

* Rust 1.101 (`rustup`): хост-тулчейн `stable-x86_64-pc-windows-gnu` + цель
  `x86_64-unknown-linux-musl` (компилятор и `rust-lld`; MSVC-линкер не нужен);
* `tools/` рядом с проектом: `linux-lts.apk` (ядро 6.18.71 и 3769 модулей),
  `jre.apk` (Alpine openjdk17-jre-headless), `minirootfs.tar.gz` (musl, libz),
  `wine-apks/` (101 apk из Alpine v3.23 community: `wine-10.19-r0`, `xvfb`,
  `mesa`/`llvm`, `xkeyboard-config` и зависимости; скачиваются `scripts/fetch_wine.py`),
  `vmtools-apks/` (13 apk: `open-vm-tools-hgfs` 13.0.0 и зависимости —
  `vmhgfs-fuse`, `glib`, `libfuse3`, `libtirpc`; скачиваются `scripts/fetch_vmtools.py`),
  `net-apks/` (23 apk, 22,3 МБ: `wpa_supplicant`, `iw`, `wireless-regdb`, прошивки
  rtw88/rtw89/rtlwifi/ath10k/ath9k_htc, `curl` 8.23.0-r0, `libcurl`,
  `ca-certificates-bundle` и зависимости; `scripts/fetch_net.py`),
  `iwlwifi-fw/` (29 прошивок Intel из `linux-firmware-intel.apk`; `scripts/fetch_iwlfw.py`),
  `syslinux` (isolinux.bin, ldlinux.c32), `xorriso` (Windows-сборка), `qemu`
  (портативный QEMU 9.2).

Команда сборки (из папки `lumen-os`):

```powershell
python scripts\build.py --cargo
```

Что произойдёт: `cargo build --release --target x86_64-unknown-linux-musl` →
выбор и распаковка `.ko` (214 модулей) → rootfs (busybox, JRE, 101 apk Wine/Xvfb,
13 apk VMware Tools, 23 apk сети/Wi‑Fi/curl, 29 прошивок iwlwifi, шрифты DejaVu, демо
`Desktop/notepad.exe`) → сборка initramfs (cpio newc + gzip) → ISO через xorriso.
Результат: `out\lumen-os.iso` (≈363,4 МБ); initramfs ~1006,5 МБ в распакованном
виде (348,2 МБ gzip). В образе — `/etc/lumen-version` (1.2.0), `/etc/os-release`
(`Lumen OS 1.2.0`) и `/etc/lumen-update.conf` с встроенным источником
обновлений `server=https://github.com/Olo478/lumen-os/releases/latest/download/lumen-update.txt`
(переопределяется переменной `LUMEN_UPDATE_URL`; строка `server=` в конфиге
или `url=` также читается, если поле отсутствует).

Только пересобрать initramfs/ISO без cargo: `python scripts\build.py`.
Только initramfs: `python scripts\build.py --no-iso`.
В другой файл (если `out\lumen-os.iso` занят запущенной ВМ):
`python scripts\build.py --out out\lumen-os-hgfs.iso`.

Если Rust/QEMU не установлены на другой машине — установите:
`rustup toolchain install stable-x86_64-pc-windows-gnu`, `rustup target add x86_64-unknown-linux-musl --toolchain stable-x86_64-pc-windows-gnu`,
`pip install pillow` (для `gen_fonts.py`, если меняете шрифты), QEMU for Windows.
Пути к инструментам можно переопределить переменной `LUMEN_TOOLS`, к QEMU — `LUMEN_QEMU`.

## Как запустить

### QEMU (рекомендуется)

```powershell
python scripts\run_qemu.py
# или вручную (для Wine рекомендуется 3072–4096 МБ; сеть — user-режим QEMU):
tools\qemu\qemu-portable-20241220\qemu-system-x86_64.exe -m 3072 -smp 2 ^
  -cdrom out\lumen-os.iso -boot d -vga std -rtc base=localtime ^
  -nic user,model=virtio-net-pci
```

`run_qemu.py` по умолчанию выделяет гостю 3072 МБ (`--mem 2048` — минимум для
работы Wine, меньше — образ может не распаковаться: initramfs занимает ~1006,5 МБ).

Без окна (для отладки, лог в `staging/serial.log`):
`python scripts\run_qemu.py --headless`

Мышь: относительное перемещение (стрелка внутри окна QEMU; для захвата курсора
щёлкните по окну). Клавиатура работает сразу.

### VMware Workstation Pro (проверено, версия 26.0.1)

1. Создайте ВМ: тип **Other 64-bit** (`other-64`), **Память — не менее 2048 МБ,
   рекомендуется 3072–4096 МБ** (проверено на 4096 МБ). Это важно: в образе
   initramfs ~1006,5 МБ в распакованном виде (348,2 МБ gzip: JRE, Wine/Xvfb,
   vmhgfs-fuse, сеть/Wi‑Fi, прошивки, модули ядра), при 256 МБ ОЗУ ядро не может
   распаковать его целиком (`Initramfs unpacking failed: write error`).
2. **Firmware: BIOS** (EFI не включать — образ грузится через ISOLINUX/CSM).
3. CD/DVD → «Использовать ISO-образ» → `out\lumen-os.iso`, галочка
   «Подключить при запуске».
4. Жёсткий диск не обязателен. Сетевой адаптер — **NAT** (`e1000`, как по
   умолчанию). Видеопамять — по умолчанию (≥ 32 МБ).
5. Запустите ВМ. Загрузка занимает ~5–15 с; на время загрузки на экране
   остаётся баннер ISOLINUX, затем появляется рабочий стол 1280×800.
   COM-порт и serial-лог не нужны: ядро выводит консоль в `tty0`.

**Общие папки.** Выключите ВМ и откройте: Правка → Настройки ВМ → вкладка
«Параметры» → «Общие папки» → «Всегда включены» → «Добавить…» (укажите папку на
хосте и её имя в госте; папок может быть сколько угодно). Запустите ВМ — в Lumen OS
откройте «Файлы» → в боковой панели пункт **«Общие папки»** (`/mnt/hgfs`), внутри
каждая общая папка под своим именем. Чтение и запись работают в обе стороны:
изменения файлов сразу видны на хосте. Устанавливать VMware Tools в гость не нужно:
`vmhgfs-fuse` и модули ядра `fuse`/`vmw_vmci` уже в образе (в логе загрузки —
`mounted VMware shared folders -> /mnt/hgfs (папок: N)`). Это работает только в
VMware; в QEMU используется FAT-диск `/dev/vda` → «Данные» (`/mnt/data`).

**Сеть и интернет.** При загрузке `lumen-init` поднимает проводной интерфейс
(e1000/vmxnet3), ждёт появления линка (до 3 с) и запрашивает адрес по DHCP
(`udhcpc`, до трёх попыток по 3 с — если служба VMware DHCP стартует позже ВМ).
Если DHCP так и не ответил (например, на хосте остановлена служба VMware DHCP
Service / `VMnetDHCP`), откройте **Настройки → Сеть**: карточка показывает линк,
IP/маску, шлюз, DNS и MAC; режим «Вручную» позволяет задать адрес (IP, маска,
шлюз, DNS) и применить его кнопкой «Применить адрес». Кнопка «Проверить связь»
пингует шлюз и `1.1.1.1`. В VMware службы `VMnetDHCP` и `VMware NAT Service`
должны быть запущены (обычно автозапуск); адрес адаптера VMnet8 на хосте можно
посмотреть командой `ipconfig`.
В QEMU сеть даёт `-nic user,model=virtio-net-pci` (адрес по DHCP), в VirtualBox — NAT.
**Wi‑Fi:** вкладка «Wi‑Fi» ищет сети (`iw`), подключает выбранную сеть с паролем
WPA2/WPA3 (`wpa_supplicant`) и получает адрес по DHCP. Перед сканированием и
подключением выставляется домен `RU` (`iw reg set RU`) — иначе каналы 5 ГГц в
мировом домене `country=00` помечены NO_IR и скан/подключение по ним не работают.
SSID из `iw scan` декодируются из экранирования `\xNN` (кириллица и другие
не‑ASCII символы), в конфиг `wpa_supplicant` имя всегда пишется в hex‑виде
(`ssid=<hex>`), поэтому кавычки и не‑ASCII больше не ломают поиск сети. Перед
запуском демона выполняется свежий `iw scan`, собираются все точки доступа
выбранного SSID (2,4 и 5 ГГц); в network‑блок пишутся `scan_ssid=1` (скрытые сети)
и `scan_freq=<частоты всех найденных точек SSID>` — лишние каналы не сканируются,
а BSSID не фиксируется: если одна точка отклоняет ассоциацию, `wpa_supplicant`
заносит её в ignore‑list и пробует следующую точку того же SSID. Тип защиты
перебирается автоматически по RSN из скана (объединённым по всем точкам SSID):
WPA2‑PSK (`WPA-PSK`, `ieee80211w=0`), WPA2‑PSK с обязательным PMF
(`ieee80211w=2`), WPA2‑PSK‑SHA256 (`WPA-PSK-SHA256`, PMF), WPA3‑SAE (`SAE`,
`ieee80211w=2`; при неудаче — с глобальным `sae_pwe=2`, H2E + hunting‑and‑pecking)
и общий переходный вариант `WPA-PSK SAE` с `ieee80211w=1`; для открытой сети —
`key_mgmt=NONE`. При неудаче стратегии перебор идёт дальше. Каждая стратегия
запускает свой экземпляр `wpa_supplicant` (фоновый процесс, `-D nl80211`, лог
`/tmp/wpa.log`); оболочка опрашивает `/sbin/wpa_cli status`
(`wpa_state=COMPLETED`) и параллельно разбирает лог:
`CTRL-EVENT-ASSOC-REJECT`/`CTRL-EVENT-AUTH-REJECT` (например, `status_code=16` или
`17`) и `skip RSN IE …` переводят перебор к следующей стратегии, не дожидаясь
таймаута (отказ ассоциации — когда отклонены все известные BSSID или прошло
4,5 с с первого отказа; `skip RSN IE` без последующей попытки ассоциации — через
2,5 с); `CTRL-EVENT-SSID-TEMP-DISABLED` (кроме `WRONG_KEY`) и ранний выход демона
прекращают стратегию. Сбой 4‑Way Handshake с PSK (`reason=WRONG_KEY`;
`could_be_psk_mismatch()` в `wpa_supplicant` срабатывает при любом обрыве на
первичном 4‑way, не только при неверном ключе) не прекращает подключение: та же
стратегия повторяется, затем пробуются каждая из найденных точек SSID по очереди
с привязкой `bssid=` и частотой этой точки (точка, на которой сорвался 4‑way,
определяется по логу и пробуется последней), а затем остальные стратегии защиты.
Неверный пароль WPA3‑SAE определяется по `AUTH-REJECT auth_type=3
status_code=15`. Если 4‑Way Handshake дошёл до конца (M3 принят и MIC сошёлся,
M4 отправлен — пароль/PSK подошёл), но затем до `WPA: Key negotiation
completed` произошёл сбой (`WPA: Failed to set PTK to the driver`,
`RSN: Failed to configure GTK`/`IGTK`, `RSN: No GTK KDE included in EAPOL-Key
msg 3/4`, `nl80211: set_key failed; err=…`), wpa_supplicant всё равно печатает
`WRONG_KEY`; оболочка извлекает строку сбоя из лога между `Sending EAPOL-Key
4/4` и отказом 4‑way и пишет «4‑way прошёл (пароль подошёл; M1–M4 по разу),
сбой ключей: <строка>», а не «неверный пароль». На стратегию даётся до 15 с (18 с для скрытой сети, не
найденной при сканировании), суммарно до 45 с. Перед стартом нового демона прежний
останавливается по SIGTERM с ожиданием завершения (чтобы не столкнуться за
интерфейс и control‑сокет). При неудаче в интерфейсе в две строки выводятся
причина (`4‑way прошёл (пароль подошёл; M1–M4 по разу), сбой ключей: <строка
ошибки после M4>`; `пароль отклонён: 4‑Way Handshake failed (WRONG_KEY; M1×…,
M2×…, M3×…, M4×…))` — видно, сколько раз пришёл M1/M3 и ушёл M2/M4;
`пароль отклонён: SAE AUTH-REJECT (status_code=15)`; `отказ ассоциации
(ASSOC-REJECT, status_code=…)`; `отказ аутентификации (AUTH-REJECT, …)`;
`не подходит защита (skip RSN IE — …)`; `сеть временно отключена wpa_supplicant
(reason=…)`; `за N с соединение не установлено` или код раннего выхода демона),
`wpa_state=…` и последние значимые строки лога. Для сбоев пароля/4‑way выводится
только причина (без хвоста), чтобы сообщение помещалось в две строки. В хвост диагностики не попадают служебные строки остановки демона
(`CTRL-EVENT-DSCP-POLICY clear_all`, `Cancelling …`, `Removing interface …`,
`wowlan status failed`), «игнор‑листа» BSSID (`Added/Removed BSSID … ignore list …`),
«Control interface command …», переходов `State: … -> …` и отладочных строк
`Shared radio frequencies` / `Determining shared …`. Если подключение не удалось,
в хвосте в первую очередь показывается строка с причиной отказа (`reason=…`,
`4-Way Handshake failed`, `CTRL-EVENT-SSID-TEMP-DISABLED`, `ASSOC-REJECT`,
`timed out`, `No suitable network found`), причём длинная строка обрезается так,
чтобы `reason=…` или `status_code=…` в конце не потерялись. Полный отчёт сохраняется в
`/tmp/wifi-diagnostics.txt` (результат, скан, список попыток со стратегиями и
строками лога, `wpa_cli status`, `wpa_cli scan_results`, `iw scan dump`,
`wpa.log`, `iw reg get`) и копируется в доступные каталоги `/mnt/...` (общие
папки VMware, диск данных, флешки).
В виртуальной машине Wi‑Fi-адаптера нет — раздел покажет «Wi‑Fi-адаптер не найден»;
на физической машине с Wi‑Fi-картой появится `wlan0`.
**Обои:** «Настройки → Обои» — 6 встроенных тем; выбор применяется сразу.

**Мышь и клавиатура.** В VMware работают сразу: клавиатура — через `serio0`,
мышь — через драйвер `vmmouse` (он создаёт два устройства «VirtualPS/2 VMware
VMMouse»: относительное для колеса и абсолютное для координат и кнопок).
Lumen OS поддерживает и относительные (`EV_REL`), и абсолютные (`EV_ABS`)
указатели. В QEMU с PS/2-мышью используется относительный режим.

В образе есть драйвер `vmwgfx` (VMware SVGA II) и `console=tty0` в командной
строке ядра. Раньше по умолчанию было `console=ttyS0` — если в ВМ нет COM-порта,
ядро не могло открыть `/dev/console`, и `lumen-init` падал с паникой Rust
(`Attempted to kill init! exitcode=0x00006500`). Теперь консоль — `tty0`, а
`lumen-init` дополнительно открывает `/dev/null` для закрытых fd 0–2 и пишет
логи без падений. Если после обновления образа виден только баннер ISOLINUX —
проверьте объём памяти (Правка → Настройки ВМ → Память, не менее 2048 МБ) и что
образ переподключён.

### VirtualBox

Создайте ВМ: тип Linux, x64, **2048 МБ ОЗУ** (рекомендуется 3072 МБ), загрузка с ISO `out/lumen-os.iso`,
«Enable EFI» **выключено** (образ загружается через BIOS/ISOLINUX). Графический
контроллер — **VBoxVGA** (в VirtualBox 7 при необходимости включите его в
«Дисплей → Графический контроллер»). Видеопамять 32 МБ. Сеть — NAT (нужна для
загрузки сайтов браузером и DHCP).

В образ добавлен драйвер `vboxvideo`, но в VirtualBox запуск не проверялся.
Гарантированно проверенные варианты — QEMU (`-vga std`, драйвер bochs) и
VMware Workstation Pro (драйвер vmwgfx).

## Краткая инструкция по интерфейсу

* **Верхняя панель** (стеклянная, как в macOS): слева логотип-«яблоко» Lumen
  (клик — меню: О системе/Диспетчер, Настройки, Обновления, Совместимость,
  Launchpad, Создать ярлык, Перезагрузить, Выключить), имя активного приложения, пункты меню «Файл Правка Вид
  Справка»; справа дата/время (МСК), переключатель **РУ/EN**, кнопка питания
  (Перезагрузить / Выключить).
* **Док внизу** (стеклянная панель, лёгкое увеличение иконки при наведении):
  Файлы, Блокнот, Minecraft, Браузер, Диспетчер задач, Совместимость, **Настройки**,
  **Обновления**, разделитель и Launchpad (сетка из 9 квадратов). Под запущенными
  приложениями — синяя точка.
* **Launchpad**: открывается иконкой в доке или из меню-логотипа; затемнение
  фона, сетка всех приложений с подписями; клик по приложению открывает его,
  Esc или клик вне — закрывает.
* **Ярлыки на рабочем столе** (когда нет видимых окон): сетка плиток в левом
  верхнем углу. Создать ярлык приложения — меню-логотип → «Создать ярлык» или
  правый клик по пустому столу → «Создать ярлык приложения…» (диалог с 11
  приложениями, Esc — отмена). Создать ярлык файла или папки — выделить его в
  «Файлах» и нажать «Создать ярлык» в тулбаре. Файл ярлыка —
  `/home/user/Desktop/<Имя>.shortcut` (`name=…`, `target=app:<ключ>` или
  `target=file:<путь>`). Двойной клик открывает приложение, папку, HTML в
  браузере, .deb в «Совместимости», .exe в Wine, текст в Блокноте; правый клик
  по ярлыку — «Открыть» / «Удалить ярлык». Ярлыки, как и всё в ОЗУ, живут до
  перезагрузки; виджетов на рабочем столе больше нет.
* **Окна**: скруглённые, с тенью и заголовком; слева три кнопки как в macOS:
  🔴 закрыть, 🟡 свернуть (восстановить — кликом по иконке в доке), 🟢 развернуть
  на весь экран (повторный клик возвращает размер). Перетаскивание за заголовок,
  клик поднимает окно наверх.

### Файлы
Проводник в духе Проводника Windows (тёмная палитра Lumen): слева «Быстрый доступ»
(Рабочий стол, Загрузки, Документы, Изображения, Главная, «Общие папки» — общие
папки VMware в `/mnt/hgfs`) и «Этот компьютер»; блок «Устройства и диски» с плитками
дисков (имя, занятость, размер, ФС), таблица «Имя / Дата изменения / Тип / Размер»
с сортировкой по клику на заголовки, панель сведений о выбранном элементе, счётчик
элементов. Двойной клик по папке — вход, по текстовому файлу (txt, md, json, …) —
открытие в Блокноте, по html — в Браузере, по `.deb`/`.exe` — в Центре
совместимости. Клавиатура: ↑/↓, Enter, Backspace. Прокрутка инерционная.

### Установить Lumen OS на диск
Отдельная программа в доке (синяя иконка с диском и стрелкой вниз), пункт «Установить
Lumen OS на диск» в Launchpad и меню-логотипе. Режим загрузки (BIOS или UEFI)
определяется сам и показан в подзаголовке окна. Шаги: 1) список дисков (модель, размер,
занятость, файловая система, что сейчас на диске); выбранный диск подсвечивается,
на диске-установщике предупреждение «это загрузочный носитель»; 2) кнопка «Далее» →
подтверждение: красный блок «Все данные на диске будут удалены», сводка (диск, размер;
для BIOS — MBR + ext4 + extlinux, для UEFI — GPT: раздел EFI (FAT32) + ext4 + GRUB),
галочка «Я согласен…» (без неё кнопка неактивна); 3) «Установить Lumen OS» → прогресс
с фазами; 4) «Установка завершена — можно перезагрузиться» или ошибка с текстом.
После перезагрузки с установленного диска: в BIOS extlinux загружает ядро и
мини-initrd из `/boot/`, в UEFI GRUB с ESP (`EFI/BOOT/BOOTX64.EFI`, `/boot/grub/grub.cfg`)
загружает `/boot/vmlinuz` и `/boot/initrd-disk.cpio.gz`; мини-initrd монтирует ext4-раздел
как корень и запускает `lumen-init` → оболочку. Требования: диск ≥ 1 ГБ; в UEFI — x86_64
и выключенный Secure Boot (GRUB без подписи), загрузка с ISO или с установленного диска.
Данные, записанные в установленной системе, при перезагрузке не сохраняются (она тоже
работает из ОЗУ — как и live-режим).

### Настройки (сеть, Wi‑Fi, обои)
Открываются из дока (шестерёнка) или меню-логотипа «Настройки». Три вкладки:
* **Сеть** — интерфейсы (eth0, …), карточка состояния (линк, IP/маска, шлюз, DNS,
  MAC), переключатель «DHCP»/«Вручную», поля IP-адрес, Маска (255.255.255.0 или
  префикс 24), Шлюз, DNS (можно несколько через запятую), кнопки «Получить по DHCP» /
  «Применить адрес», «Обновить» и «Проверить связь» (ping шлюза и 1.1.1.1 через
  `busybox ping`). Tab/клик переключают поля, Enter применяет, Esc снимает фокус.
* **Wi‑Fi** — список сетей (SSID, сигнал в дБм, «защищена»/«открыта»), поля SSID и
  Пароль (кнопка «Показать/Скрыть» показывает введённый пароль; при выборе другой
  сети старый пароль очищается), кнопки «Сканировать сети», «Подключиться»,
  «Отключиться». Если Wi‑Fi-адаптера нет (так в VMware/VirtualBox/QEMU),
  показывается пояснение.
* **Обои** — 6 карточек-миниатюр (Закат, Океан, Лес, Ночь, Рассвет, Графит); клик
  сразу меняет фон рабочего стола.

### Блокнот
«Новый» (Ctrl+N), «Открыть» (Ctrl+O — список текстовых файлов из Документов и
домашней папки), «Сохранить» (Ctrl+S). Если у документа нет пути — открывается
диалог «Сохранить файл» с полем пути (относительный путь → `/home/user`).
Поддержка: Enter, Backspace, Delete, стрелки, Home/End, PgUp/PgDn, Tab,
перенос слов, клик мышью для установки курсора. Название с «•» — есть
несохранённые изменения.

### Minecraft Launcher
* **Путь к Java** — по умолчанию `/usr/lib/jvm/java-17-openjdk/bin/java`; кнопка
  «Проверить» выполняет `java -version` и показывает версию в строке под полем и
  в журнале. Поле редактируется (клик → ввод, Tab — следующее поле, Enter — действие).
* **Имя игрока** — профиль (offline-режим, `--accessToken 0`).
* **Версия** — список из `<каталог игры>/versions/<id>/<id>.json`, переключение ◀ ▶.
* **Каталог игры** — по умолчанию `/home/user/.minecraft`.
* **Играть** — собирает команду: `java -Xms128M -Xmx512M [-Djava.library.path=…] -cp <jar + библиотеки> <mainClass> --username … --version … --gameDir … --assetsDir … --assetIndex … --uuid … --accessToken 0 --userType legacy --versionType release` + `arguments.game` / `minecraftArguments`; нативы из `natives-linux`-jar распаковываются в `versions/<id>/natives`; правила `rules` по ОС учитываются; вывод процесса читается из `/tmp/lumen-mc.log` и попадает в журнал.

В образе есть демо-версия **lumen-demo** (настоящий class-файл Java 8 + jar,
`mainClass: DemoMain`): «Проверить» → «Играть» → в журнале
`Lumen OS: Java is working!`, `JVM version: 17.0.21.1`, `Hello from Lumen Minecraft Launcher!`,
`Процесс завершён: exit status: 0`.

### Браузер
Реальная загрузка страниц по `http://` и `https://` через встроенный `/usr/bin/curl`
8.23.0-r0 в фоновом потоке (UI не подвисает): до 25 с и 5 МБ, сжатие, редиректы
(`-L`), HTTPS с корневыми сертификатами `ca-certificates-bundle`, только протоколы
HTTP/HTTPS. Пока страница грузится, показывается «Загрузка…»; после — итоговый
адрес (с учётом редиректов), заголовок окна и отрисованный текст. Ошибки (DNS,
соединение, таймаут, TLS, размер) показываются страницей «Не удалось открыть
страницу» с подсказкой и ссылками «Повторить»/«Домашняя страница»; ответы с кодом
≥400 открываются с пометкой `HTTP NNN` в строке состояния.

Адресная строка: клик — фокус и выделение всего адреса (ввод сразу заменяет его,
Backspace очищает), Enter — перейти, Esc — вернуть исходный адрес; Ctrl+L — фокус,
Ctrl+R — обновить. Если схема не указана, подставляется `https://`. Кнопки
Назад/Вперёд/Обновить.

Рендерер понимает заголовки h1–h6 (h1, h2, h3–h6), абзацы, списки `<ul>/<ol>/<li>`,
цитаты `<blockquote>`, `<hr>`, `<pre>`/код, ссылки `<a href>`, **таблицы**
(`<table>/<tr>/<th>/<td>` — сетка с заголовком и чередованием строк), **`<canvas>`**
(холст рисуется скриптом: canvas 2D или WebGL), кнопки `<button>` и элементы форм
(`<input>` — поле, флажок, кнопка; `<select>`, `<textarea>`), `alt` у картинок;
декодирует HTML-сущности (именованные и числовые); относительные ссылки, `//` и
якоря разрешаются от текущего адреса. Ответы `text/plain`, JSON и XML показываются
моноширинным текстом. Встроенные страницы: `lumen://start`, `lumen://guide`,
`lumen://compat`, демо `lumen://js` (JavaScript и canvas 2D), `lumen://webgl`
(вращающийся треугольник на шейдерах), `lumen://ts` (TypeScript); файлы с диска —
`file:///путь/файл.html`. Прокрутка — колесо, ↑/↓, PgUp/PgDn, Home; Backspace —
назад, Alt+←/→ — история.

**JavaScript и DOM.** Встроенный интерпретатор JS (без внешних зависимостей):
переменные `let/const/var`, функции и стрелочные функции, замыкания, `if/else`,
циклы `for`, `while`, `do..while`, `for..of`, `switch` (нет), `break/continue`,
`return`, `try/catch/throw`, массивы и объекты (литералы, `...`-spread, методы
`push/pop/map/filter/forEach/reduce/slice/splice/join/sort/...`), строки и их
методы, `Math`, `JSON.stringify/parse`, `Date.now()`, `parseInt/parseFloat`,
`Number/String/Boolean`, `Float32Array`/`Uint16Array`/… (массивы чисел).
Работа с DOM: `document.getElementById`, `querySelector/querySelectorAll`,
`createElement`, `appendChild`, `removeChild`, `setAttribute/getAttribute`,
`innerHTML`, `textContent`, `value`, `checked`, `style`, `el.onclick = fn`,
`addEventListener('click'|'input'|'load'|'DOMContentLoaded')`, всплытие не
моделируется; после изменения DOM страница перерисовывается. Таймеры:
`setTimeout/setInterval/clearTimeout/clearInterval`, `requestAnimationFrame`,
`console.log`, `alert`. Обработчик `onclick="…"` и ссылки `javascript:` и
`<button>` исполняются по клику. Canvas 2D: `fillStyle/strokeStyle/lineWidth/
globalAlpha/font`, `fillRect/strokeRect/clearRect`, пути (`beginPath/moveTo/
lineTo/closePath/arc/rect/roundRect`, `fill/stroke`), `fillText` (заглушка),
`save/restore/translate/rotate/scale` (заглушки), `measureText`, градиенты
(заглушка). **TypeScript**: `<script type="text/typescript">` — перед исполнением
собственный транспилятор снимает типы: аннотации параметров и переменных,
возвращаемые типы, `interface`, `type`, `enum` (превращается в объект),
generics у вызовов и функций, `as`, `!`, модификаторы `public/private/readonly/
declare/abstract/override`, `import`/`export` (импорты отбрасываются). Не
поддерживаются: классы (`class` пропускается), async/await (ключевые слова
игнорируются), генераторы, деструктуризация, spread в параметрах, `switch`,
регулярные выражения, DOM-селекторы с атрибутами и псевдоклассами,
CSS-вёрстка (стили не применяются), куки и localStorage, загрузка внешних
`<script src>` и `fetch`/`XMLHttpRequest`. Исключение JS показывается в строке
состояния браузера («JS: …»).

**WebGL** (`canvas.getContext('webgl')` / `experimental-webgl` / `webgl2`):
программный WebGL 1 на ЦП. Шейдеры GLSL: объявления `attribute/uniform/varying/
const` (float/int/bool/vec2-4/mat4), тело `void main()` — присваивания, объявления
локальных переменных, выражения (`+ - * /`, `vecN(...)`, `mat4(...)`, `float(...)`,
свizzles `.xyz/.rgb` и др., вызовы `sin/cos/tan/abs/floor/ceil/fract/sqrt/pow/
min/max/clamp/mix/step/smoothstep/length/dot/cross/normalize/reflect/atan/mod/…`).
Поддерживаются `createShader/shaderSource/compileShader/createProgram/attachShader/
linkProgram/useProgram/getAttribLocation/getUniformLocation`, `createBuffer/
bindBuffer/bufferData/createBuffer` (ARRAY_BUFFER/ELEMENT_ARRAY_BUFFER),
`enableVertexAttribArray/vertexAttribPointer`, `uniform1f/2f/3f/4f/1i/1fv/2fv/3fv/
4fv/uniformMatrix4fv`, `clearColor/clear/clearDepth/viewport`, `enable/disable`
(DEPTH_TEST, CULL_FACE), `drawArrays` (POINTS/LINES/LINE_LOOP/LINE_STRIP/TRIANGLES/
TRIANGLE_STRIP/TRIANGLE_FAN), `drawElements` (UNSIGNED_SHORT), `getExtension`
(возвращает null), `getError` (0). Отсечение по пирамиде видимости (клиппинг в
однородных координатах), перспективно-корректная интерполяция varying, z-буфер.
Не поддерживаются: текстуры, blending, фреймбуферы, несколько атрибутов одного
шейдера сверх объявленных, вложенные функции в шейдерах, `if/for` в шейдерах,
mat2/mat3.

Для выхода в интернет настройте сеть в «Настройки → Сеть» (DHCP или вручную) и
проверьте связь кнопкой «Проверить связь». Ограничения: CSS-вёрстка не
поддерживается, куки и внешние скрипты — нет, размер страницы ограничен 5 МБ
(тело — 2,5 МБ).

### Графика (OpenGL, Vulkan, WebGL)

Системная графическая поддержка встроена в образ (пакеты Alpine v3.23 в
`tools/wine-apks`, 106 пакетов, 242,3 МБ; в rootfs `Wine/Xvfb: пакетов 106,
файлов 3155`):

* **OpenGL**: Mesa 25.2.7, программный драйвер llvmpipe (`libgallium-25.2.7.so`,
  `libGL.so.1`, `libEGL.so.1`, `libGLESv2.so.2`, `libgbm`, `mesa-dri-gallium`)
  — OpenGL 4.5 Compatibility/Core, OpenGL ES 3.2 (LLVM 21.1.2).
* **Vulkan**: загрузчик `libvulkan.so.1` 1.4.321 и программный Vulkan-драйвер
  lavapipe (`libvulkan_lvp.so`, `lvp_icd.x86_64.json` из `mesa-vulkan-swrast`) —
  Vulkan 1.4.318, устройство `llvmpipe` типа CPU (`DRIVER_ID_MESA_LLVMPIPE`).
* **Утилиты проверки**: `glxinfo`, `eglinfo`, `glxgears` (`mesa-utils`),
  `vulkaninfo` (`vulkan-tools`, в т.ч. `vkcube`).

Приложение **«Графика»** (новая иконка-монитор с RGB-призмой в доке и Launchpad):
запускает под Xvfb :99 `/usr/bin/glxinfo -B` и `/usr/bin/vulkaninfo --summary`
с переменными `LIBGL_ALWAYS_SOFTWARE=1`, `GALLIUM_DRIVER=llvmpipe`,
`VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json` и показывает
карточки: «OpenGL · Mesa llvmpipe» (производитель, рендерер, версия, Core,
OpenGL ES), «Vulkan · lavapipe» (загрузчик, GPU, тип, Vulkan API, драйвер, ID),
«WebGL и библиотеки» (наличие `libGL.so.1`, `libEGL.so.1`, `libGLESv2.so.2`,
`libvulkan.so.1`, `libvulkan_lvp.so`). Кнопка «Проверить снова» (или Enter)
перезапускает проверку, статус-строка показывает итог. WebGL-контекст браузера
использует ту же программную растеризацию (см. «Браузер»). Wine получает
`opengl32.dll`, `vulkan-1.dll`, `winevulkan.dll`, `wined3d.dll` из комплекта.

### Steam (игровой лаунчер)

Новое приложение **«Steam»** (иконка-поршень в доке, 5-й слот, и в Launchpad) в
тёмно-синем оформлении Steam: шапка «STEAM · Игровой лаунчер Lumen OS» с
индикатором «Wine 10.19 · Xvfb :99», слева — библиотека игр, справа — карточка
выбранной игры. Возможности:

* **Библиотека** хранится в `/root/.config/lumen/steam-games.tsv` (имя и путь к
  `.exe`), загружается при старте; строки — иконка с буквой, имя, файл; выбор
  мышью, ↑/↓, колесо мыши прокручивает список.
* **Сканировать папки** — рекурсивно (на один уровень вглубь для `steamapps`)
  ищет `.exe` в `/home/user/{Desktop,Downloads,Documents,Games,steamapps}`,
  `/root/...`, `/usr/lumen/games`, `/opt/games` и добавляет новые игры (демо
  `Desktop/notepad.exe` и `hello.exe` находятся сразу).
* **Добавить игру по пути** — поле ввода пути к `.exe` (клик — фокус, ввод с
  клавиатуры, Backspace, Enter — добавить) и кнопка «Добавить»; дубликаты не
  добавляются, имя берётся из имени файла.
* **▶ Запустить** (или Enter) — запускает выбранный `.exe` через Wine: окно
  «Wine» открывается с программой (та же логика, что «Запустить в Wine» в
  «Совместимости»); отсутствие файла и пустая библиотека дают подсказку в
  статус-строке.
* **Убрать из библиотеки** — удаляет выбранную запись из списка и файла.
* **Установить Steam** — в фоновом потоке скачивает настоящий установщик
  `SteamSetup.exe` (CDN Valve, до 80 МБ, `curl` с таймаутом 110 с) в
  `/home/user/Downloads`; по завершении добавляет «Steam Setup» в библиотеку и
  **сам запускает установщик** в Wine (окно «Wine — SteamSetup.exe» с мастером
  «Welcome to Steam Setup» открывается автоматически; в serial-логе
  `steam: SteamSetup.exe загружен, запускаю установщик (Wine)…`, затем
  `wine: SteamSetup.exe запущен`). Ошибки загрузки показываются в статус-строке.
* **Открыть Steam** — кнопка рядом с «Установить Steam»: если Steam уже
  установлен (`steam.exe` в `/home/user/.wine/drive_c/Program Files (x86)/Steam`,
  `Program Files/Steam`, `Steam` или `Games/Steam`), запускает его через Wine;
  если установлен только `SteamSetup.exe` — запускает установщик; если нет
  ничего — пишет подсказку в статус-строке. Установленный Steam при старте и
  при «Сканировать папки» также добавляется в библиотеку как «Steam»
  (установка Steam под Wine зависит от сети и GPU-возможностей Wine).

### Диспетчер задач

### Центр обновлений
Открывается зелёной иконкой в доке, плиткой в Launchpad или из меню-логотипа
«Обновления». Окно в стиле системного центра обновлений Windows, но без поля
«сервер»: источник встроен в образ (`/etc/lumen-update.conf`,
`server=https://github.com/Olo478/lumen-os/releases/latest/download/lumen-update.txt`).
В шапке — иконка обновления, установленная версия (`/etc/lumen-version`, в
сборке 1.2.0), строка состояния и кнопка «Проверить обновления»; ниже —
карточка состояния с прогресс-баром и кнопками действия, «Журнал обновлений»
(установленные версии с датой и заголовком, хранится в `history.txt` в
хранилище) и подвал «Источник: GitHub · github.com/Olo478/lumen-os» и
«Хранилище обновлений: …».

* **Автопроверка.** При открытии окна проверка запускается сама; затем в
  фоне каждые 360 минут (пока статус «у вас последняя версия» или «ошибка»).
* **Фазы:** «Проверка…» → «У вас последняя версия» / «Доступно обновление» /
  «Ошибка» (с кнопкой «Повторить»); после установки —
  «Установлено, нужна перезагрузка» и кнопки «Перезагрузить сейчас» / «Позже».
* **Язык меняется** переключателем РУ/EN в верхней панели.

Как работает:
* **Проверка.** `curl` загружает текстовый манифест `lumen-update.txt` в фоне
  (до 20 с, до 64 КБ, только http/https). Формат — строки `ключ=значение`:
  `version`, `date`, `title`, `size`, `sha256`, `url` (можно относительный путь),
  `notes` (заметки через `|`). Версия сравнивается с установленной численно
  (`1.2.1 > 1.2.0`). Если на сервере новее — карточка «Доступно обновление» с
  датой, размером и заметками и кнопка «Скачать и установить»; иначе — «У вас
  последняя версия» и время проверки.
* **Загрузка.** `curl -L` в фоновом потоке (до 10 минут и 100 МБ) во временный
  `.part`-файл в хранилище, с прогресс-баром. Хранилище — смонтированный диск
  данных `/mnt/data` (QEMU FAT-диск) или первая доступная для записи общая папка
  VMware `/mnt/hgfs/<папка>`; в ней создаётся каталог `.lumen-update`. Обычная
  папка `/mnt/data` в ОЗУ хранилищем не считается; если хранилища нет, пакет идёт
  в `/tmp` и обновление действует только до перезагрузки. Путь хранилища показан в
  окне и в журнале.
* **Проверка целостности.** SHA-256 через `/bin/busybox sha256sum` и, если указан,
  размер файла. При несовпадении пакет удаляется и показывается ошибка.
* **Установка.** Пакет — `.tar.gz` с файлами относительно корня (`etc/lumen-version`,
  `home/user/Documents/…`, при необходимости `bin/lumen-shell` и т. д.). Архив
  распаковывается в `/tmp/lumen-upd-<версия>`, затем файлы атомарно заменяются
  через rename (поэтому можно обновлять и запущенные бинарники), каталоги
  создаются, симлинки пересоздаются. Пакет переименовывается в
  `<хранилище>/.lumen-update/<версия>.tar.gz`.
* **Перезагрузка.** «Перезагрузить сейчас» перезагружает ВМ («Позже» откладывает
  до следующей загрузки вручную). При загрузке
  `lumen-init` сканирует `/mnt/data/.lumen-update/` и `/mnt/hgfs/*/.lumen-update/`,
  берёт пакеты новее установленной версии, распаковывает и применяет поверх
  rootfs до запуска оболочки; в serial-логе — `updates: применено обновление
  1.2.1 (4 файлов) из /mnt/hgfs/hostshare1/.lumen-update/1.2.1.tar.gz` и
  `updates: всего применено обновлений: 1`.

Сборка пакета и манифеста — `scripts/make_update.py`:

```powershell
python scripts\make_update.py --version 1.2.1 --date 29.12.2026 `
  --title "Обновление 1.2.1" --notes "Изменение 1|Изменение 2" `
  --src update-root --base-url "https://…/updates" --out-dir dist
```

Каталог `--src` — будущие файлы rootfs (например, `etc/lumen-version`,
`home/user/Documents/new.txt`). Скрипт создаёт `dist\lumen-update-1.2.1.tar.gz` и
`dist\lumen-update.txt` с автоматическими `size`, `sha256` и `url`.

### Канал обновлений на GitHub Releases
Обновления раздаются через **GitHub Releases** репозитория `Olo478/lumen-os`
(бесплатно, до 1000 ассетов на релиз, файл < 2 ГиБ, без лимита трафика; curl
следует редиректам на `objects.githubusercontent.com`). Постоянная ссылка
канала, встроенная в образ:
`https://github.com/Olo478/lumen-os/releases/latest/download/lumen-update.txt`
— это всегда последний опубликованный не-draft/не-prerelease релиз.

Публикация релиза (владелец `Olo478`; можно через GitHub CLI `gh release create v1.2.1 dist\lumen-update.txt dist\lumen-update-1.2.1.tar.gz` или через API с токеном с правом `repo`):

1. Собрать пакет и манифест (абсолютный `url` указывает на тот же релиз):
   ```powershell
   python scripts\make_update.py --version 1.2.1 --date 29.12.2026 ^
     --title "Обновление 1.2.1" --notes "Изменение 1|Изменение 2" ^
     --src update-root ^
     --base-url "https://github.com/Olo478/lumen-os/releases/download/v1.2.1" ^
     --out-dir dist
   ```
2. На странице `https://github.com/Olo478/lumen-os/releases/new` создать
   релиз с тегом `v1.2.1` и прикрепить `dist\lumen-update.txt` и
   `dist\lumen-update-1.2.1.tar.gz` (ассеты релиза, не исходники).
3. Центр обновлений Lumen OS сам увидит новую версию: «Проверить обновления»
   или фоновая проверка.

**Статус на 30.12.2026:** репозиторий `Olo478/lumen-os` создан, релиз
`v1.2.1` («Lumen OS 1.2.1 — плавность, центр обновлений и метка «123» на обоях»)
опубликован с ассетами `lumen-update.txt` (593 Б) и `lumen-update-1.2.1.tar.gz`
(1 003 196 Б, SHA-256 `5082b0922f25673b76574c0dbff159223165ff6c8bc9c14c0be07a6f55085afd`);
обе ссылки `releases/latest/download/…` отдают 200. Пакет 1.2.1 заменяет
`bin/lumen-shell` (права 755) и добавляет `/etc/lumen-wallpaper-tag` = `123` —
после обновления старой 1.2.0 и перезагрузки на обоях появляется крупная
надпись «123» (`wallpaper.rs: draw_tag`, флаг сборки `LUMEN_WALLPAPER_TAG`). Если репозитория/релиза
нет, GitHub отвечает `HTTP 404` — именно это показывает центр обновлений
(«сервер вернул HTTP 404»). Для HTTPS-сертификатов в образе уже есть
`ca-certificates-bundle`. Проверенные альтернативы: Cloudflare R2 (10 ГБ·мес
бесплатно, без платы за трафик) и Яндекс Диск (нужна промежуточная ссылка,
т. к. API возвращает временный `href`).

**Обновление 1.4.7 (30.12.2026):** исходники 1.4.7 выложены в ветку `main`
репозитория `Olo478/lumen-os`, опубликован релиз `v1.4.7` («Обновление 1.4.7 —
Wi-Fi: диагностика причины отказа») с ассетами `lumen-update.txt` (766 Б) и
`lumen-update-1.4.7.tar.gz` (1 097 396 Б, SHA-256
`d7ecf093031975cde10e3c6bb8414c1aa9c2827c5e55f29a7289b9f8f9a0fd5a`):
`releases/latest/download/lumen-update.txt` теперь отдаёт манифест 1.4.7 —
центр обновлений предложит обновление с любой установленной версии (пакет
заменяет `bin/lumen-shell`, `/etc/lumen-version` и `/etc/os-release`).

**Обновление 1.4.8 (30.12.2026):** исходники 1.4.8 выложены в ветку `main`
репозитория `Olo478/lumen-os`, опубликован релиз `v1.4.8` («Обновление 1.4.8 —
Wi-Fi: подключение с первого нажатия») с ассетами `lumen-update.txt` (882 Б) и
`lumen-update-1.4.8.tar.gz` (1 113 678 Б, SHA-256
`05f41f78dfe1fca1133f75142ace3f56b3036bcd06845cf8161fd6962d5b660f`):
`releases/latest/download/lumen-update.txt` отдаёт манифест 1.4.8 — центр
обновлений предложит обновление с любой установленной версии (пакет заменяет
`bin/lumen-shell`, `/etc/lumen-version` и `/etc/os-release`).

**Обновление 1.4.9 (30.12.2026):** исходники 1.4.9 выложены в ветку `main`
репозитория `Olo478/lumen-os`, опубликован релиз `v1.4.9` («Обновление 1.4.9 —
Wi-Fi: перебор точек и стратегий после WRONG_KEY, показ пароля») с ассетами
`lumen-update.txt` (1214 Б) и `lumen-update-1.4.9.tar.gz` (1 122 237 Б, SHA-256
`77b915738daa0363a9374d0d91e223f39c48fa60626ed302db54cec886847eaa`):
`releases/latest/download/lumen-update.txt` отдаёт манифест 1.4.9 — центр
обновлений предложит обновление с любой установленной версии (пакет заменяет
`bin/lumen-shell`, `/etc/lumen-version` и `/etc/os-release`).

**Обновление 1.4.16 (31.12.2026):** исходники 1.4.16 выложены в ветку `main`
репозитория `Olo478/lumen-os`, опубликован релиз `v1.4.16` («Обновление 1.4.16 —
исправлены паника после обновления и загрузка с диска (syslinux)») с ассетами
`lumen-update.txt` (1035 Б) и `lumen-update-1.4.16.tar.gz` (1 774 338 Б, SHA-256
`3d7848f345d659cbb6f0e75663a9e6a3c79b5876908c63b0edab766a64b57e2a`):
`releases/latest/download/lumen-update.txt` отдаёт манифест 1.4.16 — центр
обновлений предложит обновление с любой установленной версии (пакет заменяет
`init` (0755), `bin/lumen-shell`, `/etc/lumen-version` и `/etc/os-release`).

**Обновление 1.4.15 (31.12.2026):** исходники 1.4.15 выложены в ветку `main`
репозитория `Olo478/lumen-os`, опубликован релиз `v1.4.15` («Обновление 1.4.15 —
ярлыки на рабочем столе, без виджетов, автозапуск установщика Steam») с ассетами
`lumen-update.txt` (1100 Б) и `lumen-update-1.4.15.tar.gz` (1 773 170 Б, SHA-256
`ced90eaddde609406f39aa1a0572c446c8f8c4d1459ec7f83626d68bad61d723`):
`releases/latest/download/lumen-update.txt` отдаёт манифест 1.4.15 — центр
обновлений предложит обновление с любой установленной версии (пакет заменяет
`init`, `bin/lumen-shell`, `/etc/lumen-version` и `/etc/os-release`).

**Обновление 1.4.14 (31.12.2026):** исходники 1.4.14 выложены в ветку `main`
репозитория `Olo478/lumen-os`, опубликован релиз `v1.4.14` («Обновление 1.4.14 —
графика OpenGL/Vulkan/WebGL, Steam и JavaScript/TypeScript в браузере») с ассетами
`lumen-update.txt` (1466 Б) и `lumen-update-1.4.14.tar.gz` (5 181 574 Б, SHA-256
`89b3548b683a98b4d99a4d9eb7cb40b31b121716c155855184bd4e920ed39961`):
`releases/latest/download/lumen-update.txt` отдаёт манифест 1.4.14 — центр
обновлений предложит обновление с любой установленной версии (пакет заменяет
`init`, `bin/lumen-shell`, `/etc/lumen-version`, `/etc/os-release` и добавляет
библиотеки и утилиты графики: `libvulkan.so.1`, `libvulkan_lvp.so`, `lvp_icd`,
`glxinfo`, `eglinfo`, `glxgears`, `vulkaninfo`, `vkcube`).

**Обновление 1.4.13 (31.12.2026):** исходники 1.4.13 выложены в ветку `main`
репозитория `Olo478/lumen-os`, опубликован релиз `v1.4.13` («Обновление 1.4.13 —
исправлен сбой потока загрузки браузера (паника из-за println в синхронизации часов)»)
с ассетами `lumen-update.txt` (1160 Б) и `lumen-update-1.4.13.tar.gz` (18 001 378 Б,
SHA-256 `5fd7ed41b35cb058ec3c56b8f5535ea66c0c5f7f97478578f49d9dc843a1e3bc`):
`releases/latest/download/lumen-update.txt` отдаёт манифест 1.4.13 — центр
обновлений предложит обновление с любой установленной версии (пакет заменяет
`init`, `bin/lumen-shell`, `lib/modules/` — все 214 модулей и `modules.order`,
`/etc/lumen-version` и `/etc/os-release`).

**Обновление 1.4.12 (31.12.2026):** исходники 1.4.12 выложены в ветку `main`
репозитория `Olo478/lumen-os`, опубликован релиз `v1.4.12` («Обновление 1.4.12 —
синхронизация часов (NTP/HTTP Date): исправлена ошибка certificate is not yet valid»)
с ассетами `lumen-update.txt` (1088 Б) и `lumen-update-1.4.12.tar.gz` (18 000 462 Б,
SHA-256 `81512831d6bc1c2700f3554ded77f62997e83fd676c2b513acdea73a90e0a05b`):
`releases/latest/download/lumen-update.txt` отдаёт манифест 1.4.12 — центр
обновлений предложит обновление с любой установленной версии (пакет заменяет
`init`, `bin/lumen-shell`, `lib/modules/` — все 214 модулей и `modules.order`,
`/etc/lumen-version` и `/etc/os-release`).

**Обновление 1.4.11 (31.12.2026):** исходники 1.4.11 выложены в ветку `main`
репозитория `Olo478/lumen-os`, опубликован релиз `v1.4.11` («Обновление 1.4.11 —
Wi-Fi: криптомодули ядра, исправлен сбой set_key err=-2») с ассетами
`lumen-update.txt` (914 Б) и `lumen-update-1.4.11.tar.gz` (17 989 585 Б, SHA-256
`7e0c5c4c885be7433a832bca634411cf67ef5cce7b33d6ba65073761e7625d82`):
`releases/latest/download/lumen-update.txt` отдаёт манифест 1.4.11 — центр
обновлений предложит обновление с любой установленной версии (пакет заменяет
`init`, `bin/lumen-shell`, `lib/modules/` — все 214 модулей и `modules.order`,
`/etc/lumen-version` и `/etc/os-release`).

**Обновление 1.4.10 (31.12.2026):** исходники 1.4.10 выложены в ветку `main`
репозитория `Olo478/lumen-os`, опубликован релиз `v1.4.10` («Обновление 1.4.10 —
Wi-Fi: пароль подошёл, показываем причину сбоя после M4») с ассетами
`lumen-update.txt` (1460 Б) и `lumen-update-1.4.10.tar.gz` (1 124 709 Б, SHA-256
`346562a63f072bf9646ccdeaf4fb7360a8f4ee200ace808c86e8c82ad526f7c4`):
`releases/latest/download/lumen-update.txt` отдаёт манифест 1.4.10 — центр
обновлений предложит обновление с любой установленной версии (пакет заменяет
`bin/lumen-shell`, `/etc/lumen-version` и `/etc/os-release`).

### Диспетчер задач
Сводные карточки: ЦП (загрузка между обновлениями по `/proc/stat`), Память
(`/proc/meminfo`), Процессы, Аптайм. Таблица процессов: PID, имя, ЦП %, память
RSS, состояние, команда; обновление раз в секунду; выбор строки кликом или
стрелками, Delete или кнопка «Завершить процесс» — SIGTERM выбранному процессу
(PID 1 и сама оболочка защищены), кнопка «Обновить». Прокрутка — колесо.

### Центр совместимости (.deb и .exe)
* **.deb**: двойной клик по пакету в «Файлах» (демо —
  `Downloads/lumen-hello_1.0.0_all.deb`) запускает установку: ar-архив
  разбирается, `control.tar.*` и `data.tar.*` (gzip/xz/bzip2) распаковываются
  через `/bin/busybox` в `/usr/lumen/deb/<пакет>/root`, из `control` и
  `usr/share/applications/*.desktop` извлекаются Package/Version/Architecture и
  команда Exec. Пакет появляется в списке слева; «Запустить» (или Enter)
  выполняет команду в фоне (`busybox sh -c` с PATH/ROOT/LD_LIBRARY_PATH, лог в
  `/usr/lumen/cap/run-<имя>.log`, хвост лога и журнал показываются в окне),
  «Удалить» убирает пакет из `/usr/lumen/deb`, «Папка пакета» показывает путь.
  Поддерживаются скрипты (`#!/bin/sh`) и программы под musl/статические.
* **.exe**: двойной клик по `Desktop/hello.exe`, `Desktop/notepad.exe` или
  другому .exe открывает сведения о PE-файле: сигнатура MZ/PE, PE32/PE32+,
  архитектура (x86/x64/ARM64), подсистема (Windows GUI/консоль/EFI/…), DLL или
  .NET, размер и хэш. Кнопка **«Запустить в Wine»** (или Enter) запускает файл
  через встроенный Wine 10.19 на Xvfb :99 — открывается окно Wine; демо для
  запуска — `Desktop/notepad.exe`. Подробнее — раздел «Wine» ниже.

### Wine (Windows-программы .exe)
* Нажмите «Запустить в Wine» в центре совместимости — откроется окно
  «Wine — notepad.exe» с виртуальным рабочим столом 800×600, внутри которого
  работает окно программы (для демо — «Untitled - Notepad»).
* Мышь и клавиатура работают: клик внутри окна Wine ставит курсор, ввод идёт в
  текущей раскладке (РУ/EN переключается пилюлей в верхней панели), колесо
  прокручивает. Пока окно Wine открыто, его кадр опрашивается ~22 раза в секунду
  и перерисовывается только при изменении содержимого Xvfb.
* Закрытие окна Wine (🔴) останавливает Wine; повторный запуск открывает свежую
  программу. Держится одно окно Wine: новый запуск заменяет предыдущее.
* Проверено на `Desktop/notepad.exe`: окно Блокнота открывается, ввод
  «Hello Wine!» доходит до приложения (Ln 1, Col 12), после закрытия и повторного
  запуска — новый пустой документ (Ln 1, Col 1).
* Если Wine пишет «Xvfb завершился … symbol not found» — в ВМ не хватает ОЗУ
  (нужно ≥ 2048 МБ, рекомендуется 3072–4096 МБ): при 1024 МБ initramfs
  распаковывается не полностью.

### Java в образе
JRE 17 (Alpine `openjdk17-jre-headless`, сборка под musl) лежит в
`/usr/lib/jvm/java-17-openjdk`; в `PATH` добавлен `…/bin`, заданы `JAVA_HOME` и
`LD_LIBRARY_PATH`. Для полноценного клиента Minecraft нужны OpenGL и оконная
система — в минимальной framebuffer-среде их нет, поэтому лаунчер проверяет и
запускает Java-процесс (classpath, mainClass, аргументы, нативы), а сама
3D-игра требует графического окружения. Headless-JRE достаточно для запуска
JVM и любых консольных/серверных Java-программ.

## Что проверено

QEMU 9.2 (`-vga std`, TCG; проверки ранних сборок — 1280 МБ, текущая сборка с Wine — 3072 МБ):

1. Загрузка ISO через ISOLINUX → ядро → initramfs → `lumen-init` → `lumen-shell`, появление рабочего стола (1280×800).
2. Клик по карточке «Файлы» → окно файлового менеджера; двойной клик по папке `Documents` → переход внутрь.
3. Двойной клик по `welcome.txt` → Блокнот открыл файл; ввод текста в русской раскладке, Enter, Backspace; Ctrl+S → «Сохранено: /home/user/Documents/welcome.txt».
4. «Новый» → ввод текста → Ctrl+S → диалог «Сохранить файл» → Enter → `/home/user/Заметка.txt`.
5. Minecraft: «Проверить» → `openjdk version "17.0.21.1" 2026-11-17`; «Играть» → демо-версия выполнилась, журнал показал вывод JVM и `exit status: 0`.
6. Меню питания → «Выключить» → `reboot: Power down`.

VMware Workstation Pro 26.0.1 (процессор 2 vCPU, BIOS, `-vga`-эквивалент SVGA II):

7. Загрузка ISO → `lumen-init: modules loaded: 22 ok, 0 failed` → `/dev/fb0 ready` → `lumen-shell: framebuffer 1280x800` → `desktop ready`, рабочий стол виден (скриншот `docs/screenshots/07-vmware-workstation.png`). В сборке с Wine проверено на 4096 МБ; для ранних сборок без Wine — 1024 и 1280 МБ; при 256 МБ распаковка initramfs падает с `write error`.
8. Оригинальная ВМ `LumenOS.vmx` пользователя (без COM-порта, 4096 МБ) с новым ISO: в `vmware.log` появилась строка `SVGA: Guest reported SVGA driver` — рабочий стол загружается.
9. Клон с VNC: `lumen-shell: input devices: keyboard=true mouse=true` (vmmouse найден); перемещение курсора и клик через VNC-ввод открывают окно «Файлы» (`vmtest2\clone-click-files.png`). Мышь в VMware работает.
10. Новый рабочий стол в стиле macOS: стеклянная верхняя панель с логотипом-меню и именем активного приложения, док с увеличением иконок, 8 виджетов (погода, календарь, часы, система, файлы, заметки, Minecraft, браузер) — скриншоты `docs/screenshots/08-macos-desktop.png`.
11. Launchpad: открытие из дока, сетка приложений, запуск Браузера кликом по плитке, закрытие Esc — `docs/screenshots/09-launchpad.png`.
12. Браузер: стартовая страница `lumen://start` (HTML-рендер с заголовками, списком, цитатой и ссылками; в финальной сборке — с описанием загрузки сайтов по http/https) — `docs/screenshots/10-browser.png`.
13. Диспетчер задач: открытие из дока, процессы `lumen-init` (PID 1) и `lumen-shell`, загрузка ЦП/память/аптайм, автообновление — `docs/screenshots/11-task-manager.png`.
14. Совместимость .deb: двойной клик по `lumen-hello_1.0.0_all.deb` в «Загрузках» → установка в `/usr/lumen/deb/lumen-hello_1.0.0_all-lumen-hello` (в serial-логе `compat: Пакет lumen-hello 1.0.0 (all) установлен… найдено команд запуска: 1`), «Запустить» → в журнале вывод скрипта: «Привет из пакета lumen-hello (Lumen OS)!», `exit status: 0` — `docs/screenshots/12-compat-deb.png`.
15. Совместимость .exe: двойной клик по `Desktop/notepad.exe` → сведения «EXE · x64 (AMD64) · Windows GUI · секций: 17», PE32+, размер, хэш, кнопка «Запустить в Wine» — `docs/screenshots/14-compat-exe-wine.png`.
16. Кнопки окна: 🟡 сворачивает окно (возврат кликом по иконке в доке), 🟢 разворачивает и возвращает размер, 🔴 закрывает окно; при свёрнутом окне снова видны виджеты.
17. Wine: «Запустить в Wine» → окно «Wine — notepad.exe» с Блокнотом Windows на виртуальном рабочем столе 800×600 (Xvfb :99); клик в поле ввода, переключение EN, ввод «Hello Wine!» → текст появился в Блокноте (`Ln 1, Col 12`) — `docs/screenshots/15-wine-notepad.png`.
18. Закрытие окна Wine (🔴) → возврат к «Совместимости»; повторный запуск открывает чистый «Untitled - Notepad» (`Ln 1, Col 1`) — старый процесс Wine остановлен. Serial-лог: `wine: notepad.exe запущен (…)`, `wine: окно открыто для …`.
19. Плавность: обновление видеопамяти — только изменившиеся строки (diff-present по сцене), курсор выводится поверх без полной перерисовки; кадр Wine обновляется только при изменении содержимого Xvfb.
20. Общие папки VMware: клон с двумя общими папками (`hostshare1`, `hostshare2`) → в логе загрузки `modules loaded: 24 ok, 0 failed` и `mounted VMware shared folders -> /mnt/hgfs (папок: 2)`; в «Файлах» появился пункт «Общие папки» → видны обе папки, `hostshare1/readme.txt` открылся в Блокноте с текстом «Привет из общей папки VMware!» — `docs/screenshots/16-vmware-shared-folders.png`.
21. Запись в общую папку: в Блокноте дописан текст « Lumen OS», «Сохранить» → «Сохранено: /mnt/hgfs/hostshare1/readme.txt», файл на хосте обновился до «Привет из общей папки VMware! Lumen OS» — `docs/screenshots/17-vmware-shared-file.png`.
22. Ядро `linux-lts` и сеть: в логе загрузки `modules loaded: 168 ok, 0 failed` (`af_packet`, e1000 и Wi‑Fi-драйверы загружены); попытка DHCP при остановленной на хосте службе `VMnetDHCP` завершилась `network: eth0 — DHCP не получен`.
23. «Настройки → Сеть»: статический адрес 192.168.225.50/24, шлюз и DNS 192.168.225.2 применены через UI → в логе `Применено: eth0 192.168.225.50/24`; «Проверить связь» → `шлюз 192.168.225.2 — доступен; интернет 1.1.1.1 — доступен` — `docs/screenshots/18-settings-network.png`.
24. «Настройки → Wi‑Fi»: в VMware-клоне (Wi‑Fi-адаптера нет) показывается сообщение «Wi‑Fi-адаптер не найден» с пояснением — `docs/screenshots/19-settings-wifi.png`.
25. «Настройки → Обои»: 6 тем-миниатюр; клик по «Океан» применил фон сразу, в логе `wallpaper: выбраны обои «Океан»` — `docs/screenshots/20-settings-wallpaper.png`, `docs/screenshots/21-desktop-wallpaper-ocean.png`.
26. Сборка (этап сети и Wi‑Fi): busybox-апплеты `udhcpc/ip/ifconfig/route/ping/nslookup`, `wpa_supplicant` 2.11, `iw` 6.17, `wireless-regdb`, прошивки Realtek/Atheros и 29 файлов iwlwifi в образе; `initramfs` 1006 МБ (348 МБ gz), ISO 363,3 МБ.
27. Браузер, загрузка сайта (клон VMware, 4096 МБ, статическая сеть 192.168.225.50/24 через «Настройки → Сеть»): ввод `example.com` в адресную строку → `https://example.com/` загружен, заголовок окна «Example Domain» и адрес обновились, текст страницы отрисован (реальный HTML example.com сейчас содержит только абзац) — `docs/screenshots/22-browser-example.png`.
28. Адресная строка и ссылки: клик по адресной строке выделяет прежний адрес (ввод заменяет его); на стартовой странице клик по ссылке `https://example.com` открывает сайт — `docs/screenshots/26-browser-address-selected.png`, `docs/screenshots/10-browser.png`.
29. Обычный HTTP: `http://neverssl.com` загрузился с заголовком, абзацами и ссылками — `docs/screenshots/23-browser-neverssl.png`.
30. Редирект и JSON: `https://httpbin.org/redirect/2` → два перенаправления → `https://httpbin.org/get`, JSON показан моноширинным текстом — `docs/screenshots/24-browser-redirect-json.png`.
31. Ошибка DNS: `http://nonexistent.invalid` → страница «Не удалось открыть страницу» с текстом `curl: (6) Could not resolve host: nonexistent.invalid (Domain name not found) — DNS-имя не найдено; проверьте DNS в «Настройки → Сеть»` и ссылками «Повторить»/«Домашняя страница»; кнопка «Назад» возвращает на ранее открытую страницу — `docs/screenshots/25-browser-dns-error.png`.
32. Сборка браузера (перед добавлением центра обновлений): в образе `curl` 8.23.0-r0, `libcurl`, `ca-certificates-bundle` (23 apk сети/Wi‑Fi/curl в `tools/net-apks`, 22,3 МБ); `initramfs` 1006 МБ (348 МБ gz), ISO 363,3 МБ (363 307 008 байт, SHA-256 `2B59601FF36AEB0E2873A70C4A9C5DE9DD513CCC5EC3D991AE9DF9C29C084F6D`).
33. Центр обновлений (клон VMware, 4096 МБ, статическая сеть 192.168.225.50/24 через «Настройки → Сеть»): новая зелёная иконка в доке (док из 9 слотов) и пункт «Обновления» в меню-логотипе; окно показывает `Lumen OS 1.2.0` и хранилище `/mnt/hgfs/hostshare1/.lumen-update`; проверка манифеста на локальном HTTP-сервере хоста (`http://192.168.88.48:8765/lumen-update.txt`) → «Доступно обновление 1.2.1» (932 Б, заметки) — `docs/screenshots/27-update-center-available.png`.
34. Установка обновления: «Скачать и установить» → загрузка, проверка SHA-256 (`6654bd43…`), распаковка и установка 4 файлов; версия в окне стала 1.2.1, пакет сохранён в `/mnt/hgfs/hostshare1/.lumen-update/1.2.1.tar.gz` — `docs/screenshots/28-update-installed.png`.
35. Перезагрузка кнопкой «Перезагрузить»: `lumen-init` применил сохранённое обновление до запуска оболочки — в serial-логе `updates: применено обновление 1.2.1 (4 файлов) из /mnt/hgfs/hostshare1/.lumen-update/1.2.1.tar.gz`, `updates: всего применено обновлений: 1`; после загрузки центр обновлений показывает `Lumen OS 1.2.1`, сохранённый адрес сервера и журнал — `docs/screenshots/29-update-after-reboot.png`.
36. Повторная проверка с настроенной сетью: «У вас последняя версия» (на сервере 1.2.1, установлена 1.2.1) — `docs/screenshots/30-update-uptodate.png`.
37. Результат обновления в файлах: в «Файлах → Документы» появился `Что нового 1.2.1.txt` (539 Б) из пакета обновления — `docs/screenshots/31-update-new-file.png`.
38. Финальная сборка с центром обновлений: `initramfs` 4589 записей, 1006,5 МБ (348,2 МБ gz), ISO 363,4 МБ (363 360 256 байт, SHA-256 `F57A3EBCC9B003FD74C1D3513FC6A53648E449FF8DBD65C6FEDC19155A52609B`); в образе `/etc/lumen-version` = 1.2.0, `/etc/lumen-update.conf`, `sha256sum` в busybox, `scripts/make_update.py`.
39. Сеть в VMware без ручной настройки (29.12.2026): службы `VMnetDHCP` и `VMware NAT Service` запущены (автозапуск), VMnet8 `192.168.225.1/24`; клон Lumen OS при загрузке получил адрес по DHCP (`network: eth0 — DHCP, … 192.168.225.133/24`) и браузер сразу открыл `https://example.com/` без настроек в «Настройки → Сеть». В `lumen-init` добавлены ожидание линка (до 3 с) и до трёх попыток DHCP, если служба DHCP на хосте поднимается позже ВМ.

40. Плавность (29–30.12.2026, клон VMware 4096 МБ, 2 vCPU): в простое оболочка просыпается только на часы/обновления — `perf: fps≈1–3 draw 4–9 мс present ≈2 мс cursor=0` (нагрузка ЦП отсутствует); при движении мыши курсор идёт быстрым путём (`present_region`) — `fps≈6–10.7 cursor=11…50`; открытие «Файлов» снято в середине анимации и после — `docs/screenshots/smooth-01-open-mid.png` / `smooth-02-open-done.png`; колесо в «Файлах» (корень ФС, 15 объектов) — экспоненциальное сглаживание `dt*22`, макс 1800 px/с: кадр в полёте и мягкая остановка — `docs/screenshots/smooth-04-scroll-mid.png`, `docs/screenshots/smooth-05-scroll-done.png`; быстрый рывок курсора: догоняющее сглаживание k=42 — `docs/screenshots/smooth-06-cursor-fly.png`, `docs/screenshots/smooth-07-cursor-stop.png`.
41. Центр обновлений переделан (тестовый ISO с локальным зеркалом): поля «Сервер обновлений» нет; при открытии автопроверка сама нашла манифест 1.2.1 — `docs/screenshots/upd3-03-available.png`; «Скачать и установить» → прогресс, SHA-256, «файлов: 4», журнал, пакет в `/mnt/hgfs/hostshare1/.lumen-update/` — `docs/screenshots/upd3-08-installed.png`.
42. Кнопка «Позже» → статус «перезагрузка отложена» — `docs/screenshots/upd3-09-snoozed.png`; «Перезагрузить сейчас» → после загрузки `updates: применено обновление 1.2.1 (4 файлов)`, версия в окне 1.2.1, «у вас последняя версия», журнал обновлений — `docs/screenshots/upd3-10-after-reboot.png`. Первая попытка установки до исправления пути на сервере: ошибка `сервер вернул HTTP 404` и кнопка «Повторить установку».
43. Финальная сборка (30.12.2026): `LUMEN_UPDATE_URL` не задан → встроен GitHub-канал; `LUMEN_CMDLINE="console=tty0 console=ttyS0 loglevel=3 quiet vt.global_cursor_default=0"` (без текстового вывода ядра поверх рабочего стола); `initramfs` 4589 записей, 1006,5 МБ (348,2 МБ gz), ISO 363,4 МБ (363 366 400 байт, SHA-256 `4FC5E346AE25F72711BADADDE500A7BEF88E5B82DA66CC1734553388600231E7`). Проверено в клоне: окно центра обновлений показывает `Lumen OS 1.2.1` (пакет 1.2.1 из предыдущего теста в общей папке применён `lumen-init`), подвал «Источник: GitHub · github.com/Olo478/lumen-os», «Хранилище обновлений: /mnt/hgfs/hostshare1/.lumen-update»; автопроверка без поля сервера выполнилась сама и честно показала «Не удалось проверить обновления — сервер вернул HTTP 404» (репозиторий/релиз на GitHub ещё не создан) — `docs/screenshots/32-update-center-github.png`.

44. Реальный канал GitHub (30.12.2026): `updater.rs` и `build.py` переименованы на `Olo478/lumen-os`, ISO пересобран, клон загружен с сетью по DHCP → центр обновлений при открытии сам запросил `https://github.com/Olo478/lumen-os/releases/latest/download/lumen-update.txt` и показал «Доступно обновление — Lumen OS 1.2.1 от 30.12.2026, 813 Б» с заметками из релиза; подвал «Источник: GitHub · github.com/Olo478/lumen-os» — `docs/screenshots/33-update-center-github-available.png`.
45. Установка с GitHub: «Скачать и установить» → пакет `lumen-update-1.2.1.tar.gz` скачан с `objects.githubusercontent.com`, SHA-256 сошёлся, «Lumen OS 1.2.1 · файлов: 4 · пакет сохранён в /mnt/hgfs/hostshare1/.lumen-update/1.2.1.tar.gz», запись в журнале — `docs/screenshots/34-update-github-installed.png`; «Перезагрузить сейчас» → в serial-логе `updates: применено обновление 1.2.1 (4 файлов)`, после загрузки `Lumen OS 1.2.1`, «У вас последняя версия», журнал обновлений — `docs/screenshots/35-update-github-after-reboot.png`.
46. Версия с меткой «123» на обоях: `build.py` получил `LUMEN_VERSION` и `LUMEN_WALLPAPER_TAG` (пишет `/etc/lumen-wallpaper-tag`), `wallpaper.rs` — `wallpaper_tag()`, `draw_tag()` (точечный шрифт 5×7, размер пикселя 14, цвет ACCENT) и `build_tagged()`, `desktop.rs` передаёт метку в кэш обоев. ISO 1.2.1 (363 366 400 Б, SHA-256 `D89D35912B740DC45FD66F08A95477B2D15E9B7434BF7D57227E3B5DEBF41338`) загружен в клоне: в окне обновлений `Lumen OS 1.2.1`, «У вас последняя версия», «Источник: GitHub · github.com/Olo478/lumen-os», на обоях крупно «123» — `docs/screenshots/36-version-1.2.1-tag-123.png`.
47. Проверка обновления 1.2.0 → 1.2.1 (клон, старый ISO `out/lumen-os-1.2.0.iso`, SHA-256 `06882AF3…`): на обоях «123» нет; центр обновлений при открытии сам нашёл релиз `v1.2.1` (979,7 КБ) с заметкой «На обоях рабочего стола появляется надпись «123» (метка версии)» — `docs/screenshots/37-old-1.2.0-update-available.png`; после «Скачать и установить» и перезагрузки пользователь подтвердил: обновление работает, «123» на обоях появилась. В `make_update.py` добавлены явные права в tar (bin/* и `--exec` — 755, остальные — 644): раньше на Windows `gettarinfo` давал 0644, и `bin/lumen-shell` после обновления не запустился бы.
48. ISO 1.3.0: установщик и новый проводник (клон VMware 4096 МБ, 2 vCPU). Инсталлятор видит `/dev/sda` (диск клона, «Lumen» FAT) и `/dev/sdb` (пустой установочный диск 5 ГБ): выбор sdb → «Далее» → чекбокс → «Установить Lumen OS» → прогресс до 100 % → «Установка завершена! … /dev/sdb» — `docs/screenshots/38-installer-disks.png`, `docs/screenshots/39-installer-confirm.png`, `docs/screenshots/40-installer-done.png`.
49. Загрузка с установленного диска (клон с одним диском `install-disk.vmdk`, без ISO): `lumen-init: Lumen OS init starting (PID 1)` → `modules loaded: 169 ok, 23 failed` (повторно загруженные virtio — `errno 17`) → `/dev/fb0 ready` → `mounted VMware shared folders -> /mnt/hgfs (папок: 2)` → DHCP `192.168.225.133/24` → `lumen-shell: desktop ready`; проводник «Этот компьютер» (плитки дисков, «Общие папки» в сайдбаре) и «Документы» (столбцы Имя/Дата изменения/Тип/Размер, подписи «Текст», «HTML», панель сведений) — `docs/screenshots/41-explorer-this-pc.png`, `docs/screenshots/42-explorer-documents.png`.
50. Финальная сборка 1.3.0 (30.12.2026): `out/lumen-os-1.3.0.iso` (382,6 МБ, 382 623 744 байт, SHA-256 `CDC2FE6D6DE52EF8C516686EB6BCB9C1F864E977583916EE5A337DCC46232B3F`; `out/lumen-os.iso` обновлён до этой же сборки); загрузка в клоне с ISO: `modules loaded: 192 ok, 0 failed`, `desktop ready`, дисковые модули (`ext4`, `sd_mod`, `ahci`, `ata_pixi`, `mptspi`, `vmw_pvscsi`, `virtio_pci`, `nvme`) в образе, e2fsprogs (`mke2fs`/`e2fsck`) и syslinux (`extlinux`, `ldlinux.c32`, `mbr.bin`) в `/bin`, `/usr/sbin`, ядро и мини-initrd в `/usr/share/lumen/install`.
51. UEFI-загрузка ISO 1.4.0 (клон VMware 4096 МБ, 2 vCPU, `firmware = "efi"`, Secure Boot off): El Torito EFI → GRUB (`Booting \`Lumen OS'`) → `lumen-init: modules loaded: 195 ok, 0 failed` → `/dev/fb0 ready` → `lumen-shell: framebuffer 1280x800` → `desktop ready`, рабочий стол без текста ядра (в cmdline добавлен `fbcon=nodefer`) — `docs/screenshots/43-uefi-desktop.png`.
52. UEFI-установка на диск (тот же клон, `/dev/sdb` 5 ГБ): установщик показывает «режим UEFI» и предупреждение «GPT: раздел EFI (FAT32), ext4 и загрузчик GRUB…»; после подтверждения — GPT, `mkfs.fat -F 32 -n LUMEN_ESP /dev/sdb1`, `mkfs.ext4 -L LUMEN_ROOT /dev/sdb2`, копирование системы, GRUB на ESP; «Установка завершена! Lumen OS установлена на диск /dev/sdb» — `docs/screenshots/44-uefi-installer-confirm.png`, `docs/screenshots/45-uefi-installer-done.png`. (Промежуточная проверка нашла, что для монтирования FAT32 в live-системе не хватало модулей `nls_cp437`/`nls_iso8859_1` — добавлены в `prepare_modules.py`, теперь `modules loaded: 195 ok, 0 failed`.)
53. UEFI-загрузка с установленного диска (клон с одним диском `install-disk.vmdk`, ISO отключён, `firmware = "efi"`): ESP с GRUB → ядро и мини-initrd с ESP → `lumen-init: Lumen OS init starting (PID 1)` → `modules loaded: 172 ok, 23 failed` (повторная загрузка ext4/virtio — `errno 17`) → `/dev/fb0 ready` → общие папки VMware, DHCP → `lumen-shell: desktop ready`; рабочий стол 1280×800 — `docs/screenshots/46-uefi-installed-disk-boot.png`.
54. Регрессия BIOS: ISO 1.4.0 в том же клоне с `firmware = "bios"` грузится ISOLINUX → `modules loaded: 195 ok, 0 failed` → `desktop ready` — `docs/screenshots/47-bios-desktop-1.4.0.png`.
55. Финальная сборка 1.4.0 (30.12.2026): `out/lumen-os-1.4.0.iso` (384,8 МБ, 384 800 768 байт, SHA-256 `1E8599A21CB0FDA37F014AE550DFCEB7038B843BD8F412AF6DC5532F53A28C16`; `out/lumen-os.iso` обновлён до этой же сборки), initramfs 4663 записей, 1032,9 МБ (367,8 МБ gz); El Torito: BIOS `boot/isolinux/isolinux.bin` + UEFI `boot/grub/efi.img`; в образе `/usr/share/lumen/install/BOOTX64-esp.efi`, `sbin/mkfs.fat`, модули `nls_cp437`/`nls_iso8859_1`/`nls_utf8`/`fat`/`vfat`/`efifb`. Дополнительно финальный ISO проверен в QEMU с OVMF (`edk2-x86_64-code.fd`, q35, 4096 МБ): `Booting \`Lumen OS'` → `modules loaded: 195 ok, 0 failed` → `lumen-shell: framebuffer 1280x800` → `desktop ready`, скриншот QEMU показывает рабочий стол.
56. USB-ввод (ISO 1.4.1, 30.12.2026; причина проблемы на ноутбуке с 1.4.0 — в образе был только `usbcore.ko` без контроллеров USB и HID): в QEMU (q35 + OVMF UEFI + `qemu-xhci`, PS/2-мышь как базовая) `modules loaded: 207 ok, 0 failed`, `input devices: keyboard=true mouse=true mice=1`; горячее подключение `usb-mouse` через QMP (`device_add usb-mouse,bus=xhci.0`) → оболочка за ≤1 с пишет `input devices: keyboard=true mouse=true mice=2` — USB-мышь через xHCI определилась (`xhci_hcd`/`xhci_pci`/`usbhid`/`hid_generic` + пересканирование `/dev/input`). В VMware (UEFI) на 1.4.1: `modules loaded: 207 ok, 0 failed`, `input devices: keyboard=true mouse=true mice=2`, `desktop ready`. Финальная сборка 1.4.1: `out/lumen-os-1.4.1.iso` (385,1 МБ, 385 062 912 байт, SHA-256 `2901868B36E696472C6F683D651A4248212F993964BBCF3797828F1F8AED9182`; `out/lumen-os.iso` обновлён до этой же сборки); в `/boot/initrd-disk.cpio.gz` (мини-initrd для установленной системы) USB-модули не входят — они загружаются из установленного rootfs.
57. Wi‑Fi (ISO 1.4.2, 30.12.2026): ошибка «wpa_supplicant не запустился: No such file or directory» — в образе бинарник лежит в `/sbin/wpa_supplicant` (apk Alpine), а `net.rs` запускал `/usr/sbin/wpa_supplicant`; путь исправлен на `/sbin/wpa_supplicant`. Точный разбор cpio initramfs 1.4.2: `/sbin/wpa_supplicant` (2 181 904 Б) есть, `/usr/sbin/wpa_supplicant` отсутствует; на месте все NEEDED-библиотеки (`libnl-3.so.200`, `libnl-genl-3.so.200`, `libpcsclite.so.1`, `libssl.so.3`, `libcrypto.so.3`, `libdbus-1.so.3`) и загрузчик `/lib/ld-musl-x86_64.so.1`; `lumen-shell` содержит строку `/sbin/wpa_supplicant` и не содержит `/usr/sbin/wpa_supplicant`. Сборка 1.4.2: `out/lumen-os-1.4.2.iso` (385,1 МБ, 385 064 960 байт, SHA-256 `B5D975CBFA60684C1DD3F4B3A3AD2E298AB04CA9F6403B8F81B154D1BAADC8E6`; `out/lumen-os.iso` обновлён до этой же сборки); VMware: `modules loaded: 207 ok, 0 failed`, `input devices: keyboard=true mouse=true mice=2`, `desktop ready`. Реальный Wi‑Fi-адаптер в ВМ недоступен, поэтому сам процесс подключения проверяется на ноутбуке; после исправления при ошибке будет показано сообщение wpa_supplicant (например, неверный пароль).
58. Wi‑Fi (ISO 1.4.3, 30.12.2026): в 1.4.2 после исправления пути подключение писало «нет соединения». Мини-тест в QEMU (ядро Lumen + `mac80211_hwsim` + `af_packet`, `wpa_supplicant` 2.11 и `wpa_cli` из `net-apks`) показал: в сборке Alpine у `wpa_supplicant` нет опции `-f` (в `usage:` её нет; `CONFIG_DEBUG_FILE` выключен) — с `-f /tmp/wpa.log` он печатал справку и завершался с кодом 0, поэтому оболочка считала запуск успешным, 8 с читала несуществующий лог и показывала «нет соединения». В рабочем режиме (без `-f`/`-B`, stdout в `/tmp/wpa.log`, `-D nl80211 -d`): `wpa_supplicant` остаётся жив, `wpa_cli status` отвечает `wpa_state=SCANNING` (rc=0), лог 26 КБ. В `net.rs` запуск переписан на фоновый процесс с логом, опросом `wpa_cli status` до 20 с (`wpa_state=COMPLETED`), ранним выходом при завершении демона и разбором причины (состояние, код выхода, хвост лога); при ошибке демон останавливается. Сборка 1.4.3: `out/lumen-os-1.4.3.iso` (385,1 МБ, 385 050 624 байт, SHA-256 `4D41F69AA1A0333F558C1C0FBDFCA195CFB530DF72DD83D1912C02A38218F9E0`; `out/lumen-os.iso` обновлён до этой же сборки); VMware: `modules loaded: 207 ok, 0 failed`, `input devices: keyboard=true mouse=true mice=2`, `desktop ready`. Реальный Wi‑Fi-адаптер в ВМ недоступен — подключение проверяется на ноутбуке; при ошибке в интерфейсе теперь виден её текст.
59. Wi‑Fi (ISO 1.4.4, 30.12.2026): после 1.4.3 пользователь увидел «wpa_supplicant завершился (код 0)». Причина: при таймауте 20 с оболочка сама останавливала `wpa_supplicant` по SIGTERM (штатный выход с кодом 0) и затем включала это в сообщение как «завершился», а `settings.rs` выводил notice одной строкой через `fit_text` и обрезал остальную диагностику (`wpa_state`, хвост лога). Исправлено в `net.rs`: различаются ранний выход демона (тогда пишется код возврата) и таймаут (пишется «за 20 с соединение не установлено»); в сообщение всегда добавляются `wpa_state=…` и последние 2 значимые строки лога (`CTRL-EVENT`, `<iface>:`, `rfkill`, `fail/error`, `reason=` и т. п.); полный отчёт `wifi-diagnostics.txt` (статус, последние 120 строк `wpa.log`, `iw dev`, `iw dev <if> link`, `rfkill`, модули Wi‑Fi/USB, `dmesg`) пишется в `/tmp` и копируется в `/mnt/...` (общие папки VMware, диск данных). В `settings.rs` ошибка Wi‑Fi выводится в две строки (`wrap_notice`), а не обрезается в одну. Сборка 1.4.4: `out/lumen-os-1.4.4.iso` (385,1 МБ, 385 087 488 байт, SHA-256 `2771B3C42A01380CBCDD358BAE15C7E847026A6A98EF2046D53E73E8F1549E9B`; `out/lumen-os.iso` обновлён до этой же сборки); в `lumen-shell` проверены строки «за 20 с соединение не установлено», `wifi-diagnostics.txt`, «wpa_supplicant завершился (код»; VMware: `modules loaded: 207 ok, 0 failed`, `input devices: keyboard=true mouse=true mice=2`, `desktop ready`. Реальный Wi‑Fi-адаптер в ВМ недоступен; подключение и новый текст диагностики проверяются на ноутбуке.
60. Wi‑Fi 5 ГГц и WPA3 (ISO 1.4.5, 30.12.2026): мини-тест в QEMU с `mac80211_hwsim` и `af_packet` показал, что `country=RU` из конфига `wpa_supplicant` применяется (`nl80211: Regulatory domain change`, `wlan0: CTRL-EVENT-REGDOM-CHANGE init=USER type=COUNTRY alpha2=RU`), но только при запуске `wpa_supplicant` — до этого (в том числе при нажатии «Сканировать сети») домен мировой `country=00`, а в нём каналы 5 ГГц помечены NO_IR; конфиг с `key_mgmt=WPA-PSK SAE` разбирается (`wpa_state=SCANNING`, rc=0). В `net.rs`: перед сканированием и перед запуском `wpa_supplicant` выполняется `iw reg set RU`; для сетей с паролем используется `key_mgmt=WPA-PSK SAE`; ожидание подключения увеличено до 30 с; в отчёт `wifi-diagnostics.txt` добавлен `iw reg get`. Сборка 1.4.5: `out/lumen-os-1.4.5.iso` (385,1 МБ, 385 083 392 байт, SHA-256 `2D7942F94EA57D111BBAB09BCE5EAE724851BF40B906C45758A167761E404B16`; `out/lumen-os.iso` обновлён до этой же сборки); в `lumen-shell` проверены строки `key_mgmt=WPA-PSK SAE`, «за 30 с соединение не установлено», `=== iw reg get ===`; VMware: `modules loaded: 207 ok, 0 failed`, `input devices: keyboard=true mouse=true mice=2`, `desktop ready`. Реальный 5 ГГц адаптер в ВМ недоступен — проверка на ноутбуке; при ошибке в интерфейсе видны `wpa_state` и последние строки лога.
61. Wi‑Fi (ISO 1.4.6, 30.12.2026): на ноутбуке после 1.4.5 подключение снова не удавалось — «за 30 с соединение не установлено; wpa_state=SCANNING; wlan0: CTRL-EVENT-DSCP-POLICY clear_all». Мини-тест в QEMU (`mac80211_hwsim`, ядро Lumen, hostapd 2.11 и `wpa_supplicant` 2.11 из net-apks, crypto-модули `ccm`/`ctr`/`gcm`/`cmac`/`aes_ti`/`ghash_generic`/`gf128mul`) показал причины: (1) `iw scan` экранирует не‑ASCII байты SSID как `\xNN` (кириллица: `\xd0\x94\xd0\xbe…`), и раньше это имя попадало в `wpa.conf` как есть — `wpa_supplicant` искал несуществующий SSID и навсегда оставался в `wpa_state=SCANNING`; (2) для WPA3‑SAE без PMF он отклонял BSS: «skip RSN IE - no mgmt frame protection enabled but AP requires it»; (3) после SIGTERM служебные строки остановки (`CTRL-EVENT-DSCP-POLICY clear_all` и др.) вытесняли из хвоста полезные строки лога. В `net.rs`: SSID из `iw scan` декодируется из `\xNN` (в списке сетей и поле SSID показывается нормальный «Домашний Wi‑Fi»), в `wpa.conf` пишется `ssid=<hex>`; перед запуском демона выполняется свежий `iw scan`, в network‑блок добавляются `scan_freq=<частота>`, `bssid=<MAC>` и `scan_ssid=1`; тип защиты берётся из RSN скана (WPA2 → `key_mgmt=WPA-PSK`; WPA3‑SAE → `key_mgmt=SAE` + `ieee80211w=2`; иначе `WPA-PSK SAE` + `ieee80211w=1`); шум остановки отфильтрован из `wifi_log_tail`, а в отчёт добавлены `wpa_cli scan_results`, `iw scan dump` и строка «скан: …». Проверено мини‑тестом (`nettest` на настоящем `net.rs`): (A) hostapd WPA2‑PSK, SSID «Домашний Wi‑Fi» (2,4 ГГц, канал 6) — `scan`: `ssid="Домашний Wi‑Fi"`, `connect`: `wpa_state=COMPLETED`, `key_mgmt=WPA2-PSK`, `freq=2437`; (B) hostapd WPA3‑SAE 5 ГГц (канал 36), SSID `Test5G` — `wpa_state=COMPLETED`, `key_mgmt=SAE`, `freq=5180`, `ieee80211w=2`; (C) несуществующий SSID `NoSuchNet` — «за 30 с соединение не установлено; wpa_state=SCANNING; nl80211: Received scan results (0 BSSes) | wlan0: Control interface command 'SCAN_RESULTS'», в отчёте `scan_results` и «скан: при сканировании сеть не найдена (скрытая сеть?)». В тесте DHCP‑сервера нет — после успешной ассоциации сообщение «сеть найдена, но DHCP не выдал адрес (udhcpc: no lease, failing)» ожидаемо. Сборка 1.4.6: `out/lumen-os-1.4.6.iso` (385,1 МБ, 385 073 152 байт, SHA-256 `175DBCA6F278BD9CE62CF6FA91E1F55279645485EB67A4712DFE9AA0E1CA4B29`; `out/lumen-os.iso` обновлён до этой же сборки); VMware (BIOS): `modules loaded: 207 ok, 0 failed`, `framebuffer 1280x800`, `input devices: keyboard=true mouse=true mice=2`, `desktop ready`. Реальный Wi‑Fi‑адаптер в ВМ недоступен — проверка на ноутбуке.
62. Диагностика Wi‑Fi (ISO 1.4.7, 30.12.2026): на ноутбуке после 1.4.6 подключение всё ещё не проходит, в сообщении были видны только строки «Removed BSSID … from ignore list (clear)» и `wpa_state=SCANNING`. По исходникам `wpa_supplicant` (`bssid_ignore.c`) разобрано: BSSID попадает в ignore list после неудачной попытки ассоциации (отказ или таймаут), а запись `(clear)` печатается при очистке списка (в т. ч. при остановке демона) — то есть сеть уже находится (правка SSID из 1.4.6 сработала), но аутентификация/ассоциация не проходит. В `net.rs`: в `wifi_log_tail` добавлены шумовые шаблоны `ignore list` и `control interface`, а в хвосте теперь приоритетом выбирается последняя строка с причиной отказа (`reason=…`, `4-Way`, `Handshake failed`, `SSID-TEMP-DISABLED`, `ASSOC-REJECT`, `timed out`, `No suitable network found`), причём при обрезке длинной строки (90 символов) сохраняется хвост `reason=…`. Проверено мини-тестом в QEMU (`mac80211_hwsim` + hostapd WPA2‑PSK `TestNet`): неверный пароль — сообщение «за 30 с соединение не установлено; wpa_state=SCANNING; wlan0: CTRL-EVENT-SSID-TEMP-DISABLED id=0 ssid="TestNet" auth_failures=2 …reason=WRONG_KEY | nl80211: Received scan results (1 BSSes)» (строк ignore list в сообщении нет, причина видна); верный пароль — ассоциация проходит (`wpa_state=COMPLETED`, в тесте без DHCP‑сервера сообщение «сеть найдена, но DHCP не выдал адрес»). Сборка 1.4.7: `out/lumen-os-1.4.7.iso` (385,1 МБ, 385 079 296 байт, SHA-256 `F490A1DD0CD87011C37F980D80573BDB0CA251CDDD151F6DD1089A4DA91AAAE4`; `out/lumen-os.iso` обновлён до этой же сборки); VMware (BIOS): `modules loaded: 207 ok, 0 failed`, `framebuffer 1280x800`, `input devices: keyboard=true mouse=true mice=2`, `desktop ready`. Реальный Wi‑Fi‑адаптер в ВМ недоступен — проверка на ноутбуке.
63. Wi‑Fi (ISO 1.4.8, 30.12.2026): на ноутбуке после 1.4.7 в сообщении появилась строка `CTRL-EVENT-ASSOC-REJECT` (отказ ассоциации уже после того, как SSID и защита из 1.4.6–1.4.7 заработали). По исходникам `wpa_supplicant` 2.11 (`events.c`, `sme.c`, `wpa_supplicant.c`) и строкам бинарника: `ASSOC-REJECT` печатается как `CTRL-EVENT-ASSOC-REJECT bssid=… status_code=%u[ timeout…]`, `AUTH-REJECT` — как `CTRL-EVENT-AUTH-REJECT <MAC> auth_type=… status_code=…`; после отказа `wpas_connection_failed` добавляет BSSID в ignore‑list и просит повторный скан через 0,1–1 с (дальше 5 и 10 с), а после более чем 3 неудач временно отключает сеть (`CTRL-EVENT-SSID-TEMP-DISABLED … reason=CONN_FAILED`); `skip RSN IE …` означает несовместимость защиты; `scan_freq` принимает список частот, `sae_pwe` — глобальный параметр (0 — только hunting‑and‑pecking, 1 — только H2E, 2 — оба). В `net.rs` (`wifi_connect`): убрана жёсткая привязка `bssid=` (она была в 1.4.6–1.4.7 и не давала перейти на другую точку того же SSID), вместо одной частоты передаются частоты всех найденных BSS SSID, добавлен перебор стратегий защиты (`wifi_strategies`: WPA2‑PSK → WPA2‑PSK+PMF → WPA2‑PSK‑SHA256 → WPA3‑SAE → WPA3‑SAE (H2E, `sae_pwe=2`) → WPA2/WPA3 `WPA-PSK SAE` с `ieee80211w=1`; для PSK‑SHA256 в разборе `iw scan` добавлен признак `has_psk256`), событийное ожидание (15 с на стратегию, 18 с для ненайденной скрытой сети, 40 с суммарно): `reason=WRONG_KEY` → сразу «неверный пароль»; `ASSOC-REJECT`/`AUTH-REJECT` → переход к следующей стратегии, когда отклонены все известные BSSID или истекли 4,5 с с первого отказа; `skip RSN IE` без последующей попытки ассоциации → отказ стратегии через 2,5 с; `CTRL-EVENT-SSID-TEMP-DISABLED` (кроме WRONG_KEY) и ранний выход демона прекращают стратегию; `wifi_disconnect` дожидается завершения прежнего `wpa_supplicant`; в `wifi_log_tail` отфильтрованы `State: … -> …`, `Determining shared …`, `Shared radio frequencies`, `Completed iteration`; в отчёт `wifi-diagnostics.txt` добавлен раздел «попытки подключения (стратегии защиты)». Проверено мини‑тестом в QEMU (`mac80211_hwsim` `radios=3`, hostapd 2.11, `nettest` на настоящем `net.rs`): A) WPA2‑PSK 2,4 ГГц, SSID «Домашний Wi‑Fi» — `scan`: `ssid="Домашний Wi‑Fi"`, подключение с первой стратегии (`wpa_state=COMPLETED`, `key_mgmt=WPA2-PSK`, `freq=2437`); B) WPA2/WPA3 transition 5 ГГц (`Test5G`, `WPA-PSK SAE`, `ieee80211w=1`) — `wpa_state=COMPLETED`, `key_mgmt=WPA2-PSK`, `freq=5180`; C) WPA3‑SAE 5 ГГц — `wpa_state=COMPLETED`, `key_mgmt=SAE`, `freq=5180`; D) неверный пароль WPA2‑PSK — 8,4 с, сообщение «неверный пароль; wpa_state=DISCONNECTED; wlan1: CTRL-EVENT-SSID-TEMP-DISABLED … reason=WRONG_KEY», в отчёте `WPA2-PSK: неверный пароль (4.5 с)`; E) WPA3‑SAE AP только с H2E (`sae_pwe=1` у hostapd) — первая стратегия `SAE` не проходит, вторая `WPA3-SAE (H2E)` с `sae_pwe=2` подключается (`wpa_state=COMPLETED`, `key_mgmt=SAE`; 32 с вместе с ожиданием DHCP без сервера); F) AP с `max_num_sta=0` — `AUTH-REJECT status_code=17`: `WPA2-PSK` (0,6 с) → `WPA2-PSK + PMF` (`skip RSN IE — no mgmt frame protection`, 3,2 с) → `WPA2/WPA3 (PSK+SAE)` (0,6 с), итог «отказ аутентификации (AUTH-REJECT, status_code=17)», в отчёте три попытки; G) две точки с одним SSID `MultiNet`, первая с `macaddr_acl=1` отклоняет: получен `CTRL-EVENT-AUTH-REJECT 02:00:00:00:00:00 … status_code=1`, затем в том же нажатии `CTRL-EVENT-CONNECTED … 02:00:00:00:02:00` (`wpa_state=COMPLETED`, `freq=2437`) — перебор точек без привязки к BSSID работает. Во всех успешных сценариях без DHCP‑сервера итоговое сообщение «сеть найдена, но DHCP не выдал адрес (udhcpc: no lease, failing)» — ожидаемо. Сборка 1.4.8: `out/lumen-os-1.4.8.iso` (385,1 МБ, 385 107 968 байт, SHA-256 `5F2859FE04729DBE8AB3E1E7B384889143054149E62A8461789A58F942ACBFAC`; `out/lumen-os.iso` обновлён до этой же сборки); в initramfs ISO проверены `etc/lumen-version` = `1.4.8` и строки новой логики; VMware (BIOS): `modules loaded: 207 ok, 0 failed`, `framebuffer 1280x800`, `input devices: keyboard=true mouse=true mice=2`, `desktop ready`. Реальный Wi‑Fi‑адаптер в ВМ недоступен — подключение с первого нажатия проверяется на ноутбуке.
64. Wi‑Fi (ISO 1.4.9, 30.12.2026): на ноутбуке после 1.4.8 при верном пароле `12345678` подключение писало «неверный пароль». Разбор `wpa_supplicant` 2.11: `reason=WRONG_KEY` печатается из `wpa_supplicant_event_disassoc_finish` → `could_be_psk_mismatch()`, которая возвращает 1 при любом обрыве на первичном PSK 4‑Way Handshake (`wpa_state == WPA_4WAY_HANDSHAKE`, `new_connection`, PSK‑тип ключа, не SAE), а не только при настоящем несовпадении ключа; значит `WRONG_KEY` может быть кратковременным сбоем, обрывом со стороны AP или следствием выбора не той точки SSID. В 1.4.8 оболочка при первом же `reason=WRONG_KEY` прекращала перебор и объявляла «неверный пароль». В `net.rs` 1.4.9: сбой 4‑way больше не прекращает подключение — причина запоминается (`last_wrong`), стратегия повторяется, затем перебираются все найденные точки SSID по одной (в конфиг добавляются `bssid=` и частота этой точки; точка, на которой сорвался 4‑way, определяется по логу `RX message 1 of 4-Way Handshake from` / `Associated with` и пробуется последней), затем идут остальные стратегии; неверный пароль WPA3‑SAE распознаётся по `CTRL-EVENT-AUTH-REJECT … auth_type=3 … status_code=15` (challenge failure); в причине выводится сводка 4‑way `M1×…, M2×…, M3×…, M4×…` (по строкам лога `RX message 1 of 4-Way Handshake`, `Sending EAPOL-Key 2/4`, `RX message 3 of 4-Way Handshake`, `Sending EAPOL-Key 4/4`); итоговое сообщение — «пароль отклонён: 4-Way Handshake failed (WRONG_KEY; M1×…, …)» или «пароль отклонён: SAE AUTH-REJECT (status_code=15)»; при обрезке длинных строк лога сохраняется не только `reason=…`, но и `status_code=…`; суммарный бюджет попыток — 45 с. В `settings.rs`: при выборе другой сети старый пароль очищается; у поля «Пароль» появилась кнопка «Показать/Скрыть». Проверено мини‑тестом QEMU (`mac80211_hwsim` `radios=3`, hostapd 2.11, `nettest` на настоящем `net.rs`, пароль `12345678`): A) WPA2‑PSK 2,4 ГГц «Домашний Wi‑Fi» — `wpa_state=COMPLETED`, `key_mgmt=WPA2-PSK`, `freq=2437`; B) WPA2/WPA3 transition 5 ГГц — `COMPLETED`, `WPA2-PSK`, `5180`; C) WPA3‑SAE 5 ГГц — `COMPLETED`, `SAE`, `5180`; D) неверный пароль WPA2‑PSK — 21,2 с, в отчёте 4 попытки: `WPA2-PSK` (4,5 с), `WPA2-PSK @ 02:00:00:00:00:00` (4,5 с), `WPA2-PSK + PMF` (`skip RSN IE`, 3,2 с), `WPA2/WPA3 (PSK+SAE)` (4,5 с); сообщение «пароль отклонён: 4-Way Handshake failed (WRONG_KEY; M1×4, M2×4, M3×0, M4×0); wlan1: CTRL-EVENT-SSID-TEMP-DISABLED … reason=WRONG_KEY»; E) WPA3‑SAE AP только с H2E — подключение второй стратегией `WPA3-SAE (H2E)`; F) `max_num_sta=0` — `AUTH-REJECT status_code=17`, три стратегии, 8,8 с; G) две точки с одним SSID, первая с `macaddr_acl=1` — переход на вторую (`02:00:00:00:02:00`) в том же нажатии; H) две точки с одним SSID и разными паролями (у первой `otherpass1`, у второй `12345678`) — после `WRONG_KEY` на первой подключение ко второй (`bssid=02:00:00:00:02:00`, `wpa_state=COMPLETED`); I) неверный пароль WPA3‑SAE — все SAE‑попытки отклонены за 0,6–0,7 с (`AUTH-REJECT auth_type=3 status_code=15`), итог «пароль отклонён: SAE AUTH-REJECT (status_code=15)», 10,5 с. Сборка 1.4.9: `out/lumen-os-1.4.9.iso` (385,1 МБ, 385 095 680 байт, SHA-256 `F0FF8A3093C523803C597B502CE835DD5DFB7FE8A29CA2A77609F25CA39187DB`; `out/lumen-os.iso` обновлён до этой же сборки); в initramfs ISO проверены `etc/lumen-version` = `1.4.9` и строки новой логики; VMware (BIOS): `modules loaded: 207 ok, 0 failed`, `framebuffer 1280x800`, `input devices: keyboard=true mouse=true mice=2`, `desktop ready`. Реальный Wi‑Fi‑адаптер в ВМ недоступен — проверка с паролем пользователя на ноутбуке.
65. Wi‑Fi (ISO 1.4.10, 31.12.2026): пользователь на 1.4.9 с сетью «Zelenyj bor» и верным паролем получил «Не удалось подключиться к «Zelenyj bor»: пароль отклонён: 4-Way Handshake failed (WRONG_KEY; M1×1, M2×1, M3×1, M4×1); wlan0: CTRL-EVENT-SSID-TEMP-DISABLED…». По исходникам `wpa_supplicant` 2.11 (`wpa.c`): M3 логируется в `wpa_supplicant_process_3_of_4` только после успешной проверки MIC (`wpa_supplicant_verify_eapol_key_mic`), а M4 отправляется в `wpa_supplicant_send_4_of_4`; значит M1..M4×1 — PSK/пароль подошли, а сбой произошёл после M4, до `wpa_supplicant_key_neg_complete` (`WPA: Key negotiation completed`): возможные причины — `Failed to set PTK to the driver`, `RSN: Failed to configure GTK`/`IGTK`, `RSN: No GTK KDE included in EAPOL-Key msg 3/4` (или сбой отправки M4); затем `failed: wpa_sm_deauthenticate()` и `could_be_psk_mismatch()` всё равно печатал `4-Way Handshake failed - pre-shared key may be incorrect` → `WRONG_KEY`. В 1.4.9 сообщение обрезалось 2‑строчным выводом и хвост скрывал эту строку. В `net.rs` 1.4.10: `four_way_counts()` (M1..M4), `post_m4_failure(log, iface)` ищет строку ошибки между `Sending EAPOL-Key 4/4` и `4-Way Handshake failed`/`CTRL-EVENT-SSID-TEMP-DISABLED` (известные: `Failed to set PTK`, `No GTK KDE`, `Failed to configure GTK`/`IGTK`, `set_key failed`, `Invalid EAPOL-Key MIC`; плюс `nl80211:`/`failed`/`error` как запасная); если M3>0 и M4>0, причина — «4-way прошёл (пароль подошёл; M1–M4 по разу), сбой ключей: <строка (до 75 символов)>» (или «M1×…, M2×…, M3×…, M4×…» при повторах), иначе по‑прежнему «пароль отклонён: 4-Way Handshake failed (WRONG_KEY; …)»; для `wrong_key` в итоговом сообщении остаётся только причина без хвоста `CTRL-EVENT-SSID-TEMP-DISABLED`, чтобы уместиться в две строки UI. Проверено мини‑тестом QEMU (`mac80211_hwsim` `radios=3`, hostapd 2.11, `nettest` на настоящем `net.rs`): A–I — без регрессий (WPA2‑PSK/WPA2‑WPA3/WPA3‑SAE/H2E/AUTH‑REJECT 17/two BSS ACL/two BSS wrong+right pass/SAE wrong pass; D — «пароль отклонён: 4-Way Handshake failed (WRONG_KEY; M1×4, M2×4, M3×0, M4×0)», I — «пароль отклонён: SAE AUTH-REJECT (status_code=15)»); J — синтетический сбой после M4 (`RSN: Failed to configure GTK`): «4-way прошёл (пароль подошёл; M1–M4 по разу), сбой ключей: RSN: Failed to configure GTK», 4 попытки (WPA2‑PSK, повтор, WPA2/WPA3, WPA3‑SAE), 2,6 с; K — синтетический сбой PTK (`nl80211: set_key failed; err=-22 Invalid argument` + `WPA: Failed to set PTK to the driver …`): «4-way прошёл (пароль подошёл; M1–M4 по разу), сбой ключей: nl80211: set_key failed; err=-22 Invalid argument», 2,6 с. Сборка 1.4.10: `out/lumen-os-1.4.10.iso` (385,1 МБ, 385 097 728 байт, SHA-256 `30D7BA861B9E59D2F9A3A0C2D029A920686AB9CFDE7EA1C272F83B1186ECF8DD`; `out/lumen-os.iso` обновлён до этой же сборки); в initramfs ISO проверены `etc/lumen-version` = `1.4.10` и новые строки; VMware (BIOS): `modules loaded: 207 ok, 0 failed`, `framebuffer 1280x800`, `input devices: keyboard=true mouse=true mice=2`, `desktop ready`. Реальный Wi‑Fi‑адаптер в ВМ недоступен — проверка на ноутбуке.
66. Wi‑Fi (ISO 1.4.11, 31.12.2026): пользователь на 1.4.10 прислал причину сбоя после M4 — `nl80211: set_key failed; err=-2 No such file or directory`. По исходникам Linux 6.18 (`net/mac80211/key.c`): для CCMP `ieee80211_key_alloc()` вызывает `ieee80211_aes_key_setup_encrypt()` и возвращает `ERR_PTR(err)`, если crypto API не нашёл алгоритм `ccm(aes)`; `crypto_larval_lookup()` в этом случае отдаёт `-ENOENT` (`-2`), и `wpa_supplicant` печатает эту строку (то же для `gcm(aes)`/`cmac(aes)` при GCMP/PMF). В образе 1.4.10 не было ни одного криптомодуля: `mac80211` использует `ccm`/`ctr`/`aes`/`gcm`/`ghash`/`cmac`, а `prepare_modules.py` выбирал только модули Wi‑Fi/DRM/дисков и т. п. (ранее мини-тест QEMU работал потому, что в его тестовом initramfs эти модули добавлялись вручную). В 1.4.11 в `prepare_modules.py` добавлены корни `ccm`, `ctr`, `gcm`, `cmac`, `ghash_generic`, `gf128mul`, `aes_ti` (214 модулей вместо 207, `missing deps: []`); в `lumen-init` `load_modules()` пропускает уже загруженные модули (проверка `/sys/module/<имя>`), `apply_saved_updates()` теперь возвращает признак применения, и после него вызывается `load_modules_after_update()` — новые модули из обновлённого `modules.order` загружаются сразу, без перезагрузки. Проверено: ISO 1.4.11 — в initramfs `etc/lumen-version` = `1.4.11`, `modules.order` 214 строк с `kernel/crypto/ccm.ko`, `ctr.ko`, `gcm.ko`, `cmac.ko`, `aes_ti.ko`, `ghash-generic.ko` и `kernel/lib/crypto/gf128mul.ko`, `/init` содержит `modules after updates` и `/sys/module/`; VMware (BIOS): `modules loaded: 214 ok, 0 failed`, `framebuffer 1280x800`, `input devices: keyboard=true mouse=true mice=2`, `desktop ready`. Сборка 1.4.11: `out/lumen-os-1.4.11.iso` (385,2 МБ, 385 153 024 байт, SHA-256 `07D8824DE28791C218DB3026D37107EC4D266A36B90DDE520458C1F3BC260B87`; `out/lumen-os.iso` обновлён до этой же сборки). Реальный Wi‑Fi‑адаптер в ВМ недоступен — проверка на ноутбуке.
67. Часы и TLS (ISO 1.4.12, 31.12.2026): пользователь на ноутбуке получил «openSSL verify result: certificate is not yet valid (9) — ошибка TLS/сертификата» (curl/OpenSSL код 60: `X509_V_ERR_CERT_NOT_YET_VALID`) — системные часы отстают от даты выпуска сертификата, а синхронизации времени в Lumen OS не было (время задаёт ядро по RTC, на старом ноутбуке часы могут быть сбиты). В 1.4.12: новый модуль `crates/lumen-shell/src/timesync.rs` — `sync(force, url_hint)`: NTP через `busybox timeout 8 busybox ntpd -q -n -p 0..3.pool.ntp.org` (флаги busybox 1.37: `-n` — не демонизироваться, `-q` — выйти после установки времени, `-p` — сервер), запасной путь — HEAD-запрос `curl -sI --proto =http` (без TLS) и разбор заголовка `Date` (IMF-fixdate), установка времени `busybox date -u -s "YYYY-MM-DD HH:MM:SS"`; принимается только время позже 2026-01-01; `clock_behind()` — часы раньше 2026-01-01. Вызовы: после успешного Wi‑Fi + DHCP в `net.rs` (фоновый поток, `sync(false, None)`); в `browser.rs::fetch_url`, `updater.rs::fetch_manifest` и `updater.rs::download_package` при ошибке curl с кодом 35/60 время синхронизируется (`sync(true, Some(url))`) и запрос повторяется один раз; подсказка центра обновлений дополнена «(проверьте дату и время)». В `lumen-init`: после DHCP в проводной сети, если время раньше 2026 года, `sync_clock_if_behind()` запускает `busybox timeout 8 busybox ntpd -q -n -p …` и пишет в лог `clock: …`. Проверено: ISO 1.4.12 — в initramfs `etc/lumen-version` = `1.4.12`, `init` 773 800 Б (строки `clock:`/`ntpd`), `bin/lumen-shell` 3 004 152 Б (строки `timesync:`, `LumenOS-timesync`), 214 модулей с `ccm.ko`; VMware (BIOS): `modules loaded: 214 ok, 0 failed`, `desktop ready`; QEMU (q35, 3072 МБ) с `-rtc base=2000-01-01T00:00:00` и сетью user (e1000): `network: eth0 — DHCP, … inet 10.0.2.15/8`, `clock: время раньше 2026 года — синхронизация по NTP`, `clock: время синхронизировано (unix 1798718687)`, `desktop ready` — часы исправлены автоматически. Сборка 1.4.12: `out/lumen-os-1.4.12.iso` (385,2 МБ, 385 171 456 байт, SHA-256 `5F963B23794FB49BC532163993BC60A9A82302E4C2D048CF36B821593D651CAA`; `out/lumen-os.iso` обновлён до этой же сборки).
68. Браузер и часы (ISO 1.4.13, 31.12.2026): после 1.4.12 пользователь на ноутбуке получил «Поток загрузки завершился неожиданно и время ожидания ответа истекло» при загрузке сайта. Воспроизведено в QEMU без serial-порта (`-serial none`, `/dev/console` = `tty0`, как на ноутбуке) с `-rtc base=2026-06-01T00:00:00`: страница `https://example.com` падала с «Ошибка загрузки / Поток загрузки завершился неожиданно» (при `console=ttyS0` и при верных часах всё работало). Причина: в `timesync::sync` использовался `println!`, а он паникует при ошибке записи в stdout (на ноутбуке stdout — консоль `tty0`/fbcon); `sync()` вызывался из потока загрузки браузера (curl код 60 → синхронизация), паника убивала поток, канал `mpsc` обрывался (`TryRecvError::Disconnected`) → страница «Поток загрузки завершился неожиданно». В 1.4.13: `timesync.rs` пишет только через `crate::klog` (stderr с `let _ = …` и `/dev/kmsg`, ошибки игнорируются, паник нет); в `browser.rs::start_fetch` тело потока обёрнуто в `std::panic::catch_unwind` — при панике возвращается `FetchResult` с ошибкой «внутренняя ошибка загрузки: <текст>» и записью в `klog`, а не обрыв канала. Проверено: ISO 1.4.13 — в initramfs `etc/lumen-version` = `1.4.13`, `bin/lumen-shell` 2 997 944 Б (строки `паника потока загрузки`, `timesync:`), `init` 773 800 Б, 214 модулей с `ccm.ko`; VMware (BIOS): `modules loaded: 214 ok, 0 failed`, `desktop ready`; QEMU без serial, `-rtc base=2026-06-01` и сеть user (e1000): браузер открыл `https://example.com` (страница Example Domain загружена), часы после синхронизации в потоке загрузки показали «чт, 31 декабря 18:27» — без падений и без «Поток загрузки завершился неожиданно». Сборка 1.4.13: `out/lumen-os-1.4.13.iso` (385,2 МБ, 385 171 456 байт, SHA-256 `7A5AB62F971B965D451544B1B90FF97694B86FECE7B59C41A190B19FA14D3143`; `out/lumen-os.iso` обновлён до этой же сборки).
Скриншоты: `docs/screenshots/`.

69. Графика, браузер и Steam (ISO 1.4.14, 31.12.2026): сборка — 388,8 МБ (189 821 сектор), SHA-256 `E7B1E19CCCF25851C0346B79A3E2BBB10E1C542B079F09BF32EF3376C7BB5C84`, `out/lumen-os.iso` обновлён до этой сборки; в rootfs `Wine/Xvfb: пакетов 106, файлов 3155` (новые `vulkan-loader`, `mesa-vulkan-swrast`, `vulkan-tools`, `mesa-utils`, `mesa-dri-gallium`), записей 4716, initramfs 1050,2 МБ (372,1 МБ gz), `bin/lumen-shell` 3 725 464 Б, модулей 215. VMware-клон (BIOS, 4096 МБ): `modules loaded: 214 ok, 0 failed`, `desktop ready`; «Графика» (новая иконка-монитор в доке, 6-й слот) — OpenGL: Mesa, `llvmpipe (LLVM 21.1.2, 256 bits)`, 4.5 Compatibility Mesa 25.2.7, Core 4.5, OpenGL ES 3.2; Vulkan: загрузчик 1.4.321, GPU `llvmpipe — ЦП (программный)`, API 1.4.318, `Mesa 25.2.7 (LLVM 21.1.2)`, `DRIVER_ID_MESA_LLVMPIPE`; библиотеки `libGL.so.1`, `libEGL.so.1`, `libGLESv2.so.2`, `libvulkan.so.1`, `libvulkan_lvp.so` — есть (serial: `graphics: OpenGL ok (llvmpipe…), Vulkan ok (GPU: llvmpipe…)`) — `docs/screenshots/48-graphics-open-gl-vulkan.png`. Браузер: `lumen://js` — таблица, кнопки-ссылки `[ +1 ]`/`[ Сброс ]` (два клика → «Нажатий: 2»), canvas 2D-анимация (круг залит, треугольник обведён, квадрат движется), текст «Анимация идёт: N с» обновляется из JS — `docs/screenshots/49-browser-js-canvas.png`; `lumen://webgl` — вращающийся треугольник с градиентом от varying-цвета (шейдеры GLSL, uniform mat4) — `docs/screenshots/50-browser-webgl.png`; `lumen://ts` — TypeScript исполнен: «Сумма расстояний: 16.41, режим: Run, add(2, 3) = 5», столбцы canvas 2D — `docs/screenshots/51-browser-typescript.png`. Steam (новая иконка-поршень в доке, 5-й слот): «Сканировать папки» → `steam: Найдено и добавлено игр: 2 (всего 2)` (найдены `Desktop/hello.exe` и `Desktop/notepad.exe`), выбор игры, «▶ Запустить» → `wine: hello.exe запущен`, `wine: окно открыто для /home/user/Desktop/hello.exe` — окно Wine с программой открылось — `docs/screenshots/52-steam-launcher.png`, `docs/screenshots/53-steam-wine-launch.png`; «Установить Steam» → `steam: старт загрузки SteamSetup.exe`, `steam: SteamSetup.exe загружен`, в библиотеке появилась игра «Steam Setup» (2,3 МБ) — `docs/screenshots/54-steam-setup-downloaded.png`. QEMU (TCG, 3072 МБ, xHCI + usb-tablet, управление через QMP `input-send-event`, 1280×800): рабочий стол загрузился; «Графика» кликом из дока — OpenGL `llvmpipe (LLVM 21.1.2, 128 bits)` 4.5 Compatibility/Core Mesa 25.2.7, OpenGL ES 3.2, Vulkan 1.4.318 lavapipe `llvmpipe (LLVM 21.1.2, 128 bits)` — `docs/screenshots/55-qemu-graphics.png`; браузер из дока, стартовая страница с новыми разделами, клик по ссылке «JavaScript и canvas 2D» → `lumen://js`: «Нажатий: 0» (кнопка `[ +1 ]`), «Анимация идёт: 5 с», canvas нарисован — `docs/screenshots/56-qemu-browser-js.png`. Пакет обновления 1.4.14: 5 181 574 Б, манифест 1466 Б, SHA-256 `89b3548b683a98b4d99a4d9eb7cb40b31b121716c155855184bd4e920ed39961`.

70. Рабочий стол без виджетов, ярлыки и Steam (ISO 1.4.15, 31.12.2026): сборка — 388,8 МБ (388 771 840 байт, 189 830 секторов), SHA-256 `470741342F4A8692D64C83BECAD4BFF1B3FA788D322A6D4B74F7AB9F0CE19C25`, `out/lumen-os.iso` обновлён до этой сборки; initramfs 372 110 315 Б gz, `bin/lumen-shell` 3 751 216 Б, `init` 773 800 Б; в rootfs `etc/lumen-version` = `1.4.15`. VMware-клон (BIOS, 4096 МБ) и QEMU (q35, 3072 МБ, TCG, `-display none`, QMP): `modules loaded: 214 ok, 0 failed`, `framebuffer 1280x800`, `input devices: keyboard=true mouse=true mice=2`, `desktop ready`. Виджетов на рабочем столе нет — `docs/screenshots/57-desktop-no-widgets.png`; меню-логотип → «Создать ярлык» → диалог «Создать ярлык приложения» с 11 приложениями — `docs/screenshots/58-logo-menu-shortcut.png`, `docs/screenshots/59-shortcut-chooser.png`. Созданы ярлыки «Браузер.shortcut» и «Steam.shortcut» через меню, «notepad.exe.shortcut» — кнопкой «Создать ярлык» в «Файлах» (в разделе «Рабочий стол» появился файл ярлыка); двойной клик по ярлыку «Браузер» открыл браузер — `docs/screenshots/60-shortcut-opens-browser.png`; двойной клик по ярлыку notepad.exe → `wine: notepad.exe запущен (/home/user/Desktop/notepad.exe)`, `wine: окно открыто для …` — окно Wine с Блокнотом. Правый клик по пустому столу → меню «Создать ярлык приложения…» → выбор Steam → `shortcuts: создан ярлык /home/user/Desktop/Steam.shortcut`; правый клик по ярлыку → «Открыть» / «Удалить ярлык» — `docs/screenshots/61-shortcut-context-menu.png`; удаление: `shortcuts: удалён ярлык /home/user/Desktop/Steam.shortcut` (`t9-after-delete.png`). Steam: «Установить Steam» → `steam: старт загрузки SteamSetup.exe` → `добавлена игра Steam Setup` → `SteamSetup.exe загружен, запуск установщика` → `wine: SteamSetup.exe запущен (/home/user/Downloads/SteamSetup.exe)`, `wine: окно открыто для …` — окно Wine с мастером «Welcome to Steam Setup» открылось само — `docs/screenshots/63-steam-setup-autolaunch.png`; после закрытия окна кнопка «Открыть Steam» снова запускает установщик (`wine: SteamSetup.exe запущен`). В ходе проверки найден и исправлен недочёт: `poll_apps` не забирал `wine_request` из `SteamApp::poll`, поэтому автозапуск установщика после загрузки не срабатывал; в первой сборке 1.4.15 (`sha256 800DD144…`) окно после загрузки не открывалось, в финальной (`47074134…`) — открывается. QEMU: меню → «Создать ярлык» → «Файлы» → ярлык «Файлы» на рабочем столе → двойной клик открыл «Файлы» — `docs/screenshots/62-qemu-shortcut-files.png`. Пакет обновления 1.4.15: `lumen-update-1.4.15.tar.gz` (1 773 170 Б, SHA-256 `ced90eaddde609406f39aa1a0572c446c8f8c4d1459ec7f83626d68bad61d723`), манифест `lumen-update.txt` (1100 Б): `version=1.4.15`.

71. Паника после обновления и загрузка с диска (ISO 1.4.16, 31.12.2026): после установки и обновления пользователь получил `KERNEL PANIC ... Attempted to kill init! exitcode=0x00000100` (`switch_root: can't execute '/init': Permission denied`), а при загрузке с установленного диска — `SYSLINUX 6.04 EDD 6.04-pre1 ... Failed to load ldlinux.c32`. Причина паники: `scripts/make_update.py` паковал `init` с правами 0644 (в пакете 1.4.15 `init` 0o644), а `overlay_walk` в `lumen-init` и `updater.rs` копировал права из пакета — после применения обновления `/init` терял +x. Исправление: `make_update.py` по умолчанию даёт `init` 0755, а `overlay_walk` в `crates/lumen-init/src/main.rs` и `crates/lumen-shell/src/apps/updater.rs` принудительно выставляет `/init` права 0755. Причина «Failed to load ldlinux.c32»: установщик создавал ext4 с 64-битными дескрипторами групп (`64bit`, desc size 64), которые не читает syslinux 6.04; на 5-ГБ диске `/boot` случайно попадал в группу 0 и загрузка работала, а на 10-ГБ диске `/boot` оказался в группе 32 и `ldlinux.sys` не мог прочитать `ldlinux.c32`. Исправление: `mkfs.ext4 -O ^64bit` в BIOS-установщике и создание `/boot` до копирования системы. Сборка 1.4.16: `out/lumen-os-1.4.16.iso` (388,8 МБ, 388 771 840 байт, SHA-256 `3F12F1C9217A13541F7A43A0B6A247A09BF5DD069BC63D369FACCE2C81CD5662`; `out/lumen-os.iso` обновлён до этой сборки), `init` 775 144 Б, `bin/lumen-shell` 3 753 520 Б, пакет обновления 1.4.16 — `init` 0o755, SHA-256 `3d7848f345d659cbb6f0e75663a9e6a3c79b5876908c63b0edab766a64b57e2a`. Проверено в VMware Workstation (BIOS, 4096 МБ, чистый диск 10 ГБ): загрузка live ISO 1.4.16 → «Установка Lumen OS» → установка на `/dev/sda` → «Перезагрузить» → установленная система загрузилась с диска через SYSLINUX (`lumen-init: modules loaded: 191 ok, 23 failed … errno 17`, `desktop ready`) — `docs/screenshots/64-installed-boot-1.4.16.png`, `docs/screenshots/65-installer-done-1.4.16.png`; на диске ext4 с desc size 32 (incompat 0x2246, без 64BIT), `/init` 100755. Обновление из центра: на диске с версией 1.4.15 центр обновлений предложил Lumen OS 1.4.16 (`docs/screenshots/66-updater-offers-1.4.16.png`), «Скачать и установить» сохранил пакет в `/mnt/hgfs/hostshare1/.lumen-update/1.4.16.tar.gz` и применил его (`/etc/lumen-version` = `1.4.16`, `bin/lumen-shell` 3 753 520 Б, `/init` 100755), «Перезагрузить сейчас» — установленная система загрузилась без паники (`desktop ready`) — `docs/screenshots/67-after-update-boot-1.4.16.png`.

## Ограничения

* Всё живёт в ОЗУ: изменения файлов в системе сохраняются до перезагрузки — в том числе в системе, установленной на диск инсталлятором (она разворачивается в tmpfs при загрузке, раздел ext4 служит источником). Для
  переноса данных в QEMU можно подключить FAT-диск
  (`-drive file=fat:rw:shared,if=virtio`) — init смонтирует его в `/mnt/data`
  («Данные»); в VMware используйте общие папки ВМ (Правка → Настройки ВМ →
  Параметры → Общие папки) — они появятся в «Файлах» в пункте «Общие папки»
  (`/mnt/hgfs`), изменения сохраняются на хосте.
* Разрешение определяется видеодрайвером (bochs в QEMU, vmwgfx в VMware → 1280×800);
  UI адаптируется к размеру кадра, но минимальный комфортный размер — 1024×768.
* Образ с Wine требует больше ОЗУ: initramfs занимает ~1006,5 МБ в распакованном
  виде (348,2 МБ gzip), поэтому рекомендуется не менее 2048 МБ (проверено на
  4096 МБ в VMware-клоне и 3072 МБ по умолчанию в `run_qemu.py`). При 256 МБ
  распаковка initramfs падает с `write error`. При 1024 МБ (старое значение для
  сборок без Wine) рабочий стол загружается, но часть файлов Wine не
  распаковывается, и запуск `.exe` падает с «Xvfb завершился (exit status: 127):
  Error relocating /usr/bin/Xvfb: pixman_transform_translate: symbol not found» —
  увеличьте память ВМ (Правка → Настройки ВМ → Память) до 3072–4096 МБ.
* Headless-JRE не содержит AWT/OpenGL — для 3D-клиента Minecraft потребовалась
  бы полноценная графическая подсистема (X11/OpenGL), которой в образе нет.
* USB-мыши и клавиатуры (HID), а также USB-накопители поддерживаются на реальном железе (xHCI/EHCI/OHCI/UHCI). Встроенные тачпады ноутбуков (I2C HID) и нестандартные устройства могут не работать — для них нужны отдельные драйверы I2C/HID.
* Загрузка: BIOS/CSM (ISOLINUX) и UEFI x86_64 (GRUB) — для ISO и установленной системы. GRUB в ISO и на ESP без подписи Microsoft, поэтому для UEFI-загрузки должен быть выключен Secure Boot (в VMware Workstation: Параметры ВМ → Параметры → снять «Secure Boot»; по умолчанию он выключен). UEFI-загрузка с USB-флешки (гибридный ISO) не настраивалась — ISO рассчитан на CD/DVD-привод ВМ.
* Сеть: проводные интерфейсы (`e1000`/`e1000e`/`vmxnet3`/`virtio_net`) настраиваются
  по DHCP или статически; Wi‑Fi требует физической Wi‑Fi-карты (в виртуальной машине
  её нет). В образе драйверы Wi‑Fi и прошивки Realtek (rtw88/rtw89/rtlwifi), Atheros
  (ath10k/ath9k_htc) и Intel iwlwifi (29 основных файлов); для части карт (MediaTek
  MT76, Broadcom, старые Intel) прошивок может не хватить. Wi‑Fi поддерживает открытые
  сети, WPA2‑PSK (включая WPA2‑PSK‑SHA256 и PMF) и WPA3‑SAE; captive-portal/веб-вход не поддерживается. Для DHCP в VMware должна
  работать служба VMware DHCP Service (`VMnetDHCP`) — её можно включить в «Службах»
  Windows; либо задать адрес вручную в «Настройки → Сеть».
* Браузер: без CSS-вёрстки и без внешних скриптов — HTML-рендерер (заголовки
  h1–h6, абзацы, списки, цитаты, код, ссылки, таблицы, `canvas`, кнопки и поля
  форм, `alt` картинок), встроенные интерпретатор JavaScript и транспилятор
  TypeScript (подмножество: без классов, async/await, генераторов,
  деструктуризации, `switch`, регулярных выражений), программный WebGL 1 без
  текстур/blending/фреймбуферов, canvas 2D без `fillText`. Куки, localStorage,
  `<script src>`, fetch/XHR, аудио/видео и CSS не поддерживаются; после изменения
  DOM страница перерисовывается целиком. Загрузка — через встроенный `curl`
  (HTTP/HTTPS, до 5 МБ, 25 с) из фонового потока; при ошибке сети показывается
  страница с подсказкой. Поддерживаются встроенные `lumen://…` и локальные
  HTML-файлы (`file://`).
* Графика программная (llvmpipe/lavapipe на ЦП): OpenGL 4.5, Vulkan 1.4 (lavapipe),
  WebGL — без аппаратного ускорения; в VMware/QEMU с виртуальным GPU всё
  рендерится на процессоре, сложные 3D-сцены могут быть медленными.
* Steam-лаунчер запускает `.exe` через тот же Wine (без DirectX и сети
  в самом Wine); установщик `SteamSetup.exe` скачивается по сети и запускается
  автоматически в Wine (мастер установки открывается), установленный Steam
  подхватывается в библиотеку и кнопкой «Открыть Steam», но полноценная
  установка и работа Steam зависят от возможностей Wine и GPU. Ярлыки рабочего
  стола хранятся в `/home/user/Desktop/*.shortcut` и, как остальные файлы
  live-системы, живут до перезагрузки.
* Wine работает через встроенный Xvfb :99 (800×600×24) и выводит окно программы
  как окно Lumen; проверены x64 Windows GUI-программы (Блокнот из комплекта
  Wine). 32-битные `.exe` (PE32) не проверялись (в образе только x86_64-часть
  Wine); DirectX, звук и сеть недоступны, установщики .NET/Gecko не запускаются
  (`WINEDLLOVERRIDES=mscoree,mshtml=`), шрифты — только DejaVu и встроенные
  шрифты Wine; окна и диалоги программы рисуются внутри её виртуального
  рабочего стола 800×600. Для запуска нужен Wine/Xvfb в образе (+≈240 МБ
  сжатых данных; ISO ≈363,4 МБ).
* Центр обновлений ставит пакеты-оверлеи `.tar.gz` (до 100 МБ; только файлы
  rootfs — ядро и initramfs не обновляются, для них нужен новый ISO). Без
  смонтированного диска данных `/mnt/data` или общей папки VMware обновление
  живёт только до перезагрузки. SHA-256 берётся из манифеста, цифровой подписи
  манифеста нет — его желательно отдавать по HTTPS или в доверенной локальной
  сети. Один встроенный канал (GitHub Releases `Olo478/lumen-os`, переопределяется
  через `/etc/lumen-update.conf`); без каналов stable/beta и без удаления
  установленных пакетов из интерфейса.
* `.deb` запускаются, если внутри скрипты или программы под musl/статические;
  бинарники под glibc (обычные Debian/Ubuntu GUI-пакеты) не запустятся — в
  образе нет `ld-linux-x86-64.so.2` и glibc, а также нет X11. Пакеты с zstd-сжатием
  не распаковываются (поддерживаются gzip/xz/bzip2).
