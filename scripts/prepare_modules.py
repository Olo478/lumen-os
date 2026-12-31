#!/usr/bin/env python3
"""Выбирает модули ядра из linux-virt.apk, необходимые Lumen OS
(DRM/fbdev, evdev, psmouse, virtio_blk + vfat), вычисляет зависимости
по modinfo и пишет их в staging/lib/modules вместе с modules.order.
"""
import gzip
import os
import sys
import tarfile

ROOT_NAMES = [
    # видео / ввод / диски / общие папки VMware
    "bochs", "vmwgfx", "vboxvideo", "evdev", "psmouse", "virtio_blk", "vfat", "fuse", "vmw_vmci",
    # диски: SATA/AHCI, IDE, SCSI (LSI/VMware PVSCSI), NVMe, ext4 — для установки на диск
    "ext4", "sd_mod", "sr_mod", "ahci", "ata_piix", "pata_acpi", "virtio_pci", "nvme",
    "mptspi", "vmw_pvscsi",
    # UEFI: EFI-фреймбуфер (efifb) и FAT (FAT32 EFI System Partition); NLS — кодовые страницы для vfat
    "efifb", "fat", "nls_cp437", "nls_iso8859_1", "nls_utf8",
    # USB: контроллеры xHCI/EHCI/OHCI/UHCI, HID-клавиатуры и мыши, USB-накопители
    "xhci_hcd", "xhci_pci", "ehci_hcd", "ehci_pci", "ohci_hcd", "ohci_pci", "uhci_hcd",
    "hid", "hid_generic", "usbhid", "usb_storage", "uas",
    # проводная сеть (VMware e1000/e1000e/vmxnet3, QEMU virtio-net)
    "e1000", "e1000e", "vmxnet3", "virtio_net", "af_packet",
    # Wi-Fi: стек 802.11 и драйверы распространённых карт
    "cfg80211", "mac80211", "rfkill",
    # криптография для mac80211: без неё установка ключей падала с err=-2 (ENOENT):
    # ieee80211_key_alloc() берёт ccm(aes) / gcm(aes) / cmac(aes) через crypto API
    "ccm", "ctr", "gcm", "cmac", "ghash_generic", "gf128mul", "aes_ti",
    "iwlwifi", "iwlmvm", "iwldvm", "iwl4965", "iwl3945", "iwlegacy",
    "rtw88_*", "rtw89_*", "mt76*", "mt7601u",
    "ath10k_pci", "ath10k_usb", "ath11k_pci", "ath12k", "ath9k", "ath9k_htc", "ath5k",
    "brcmfmac", "brcmsmac", "rtl8*", "rtlwifi", "rtl_pci", "rtl_usb",
    "rt2x00lib", "rt2x00pci", "rt2x00usb", "rt2800pci", "rt2800usb", "rt2500usb", "rt2500pci", "rt73usb",
    "mwifiex_pcie", "mwifiex_usb", "rndis_wlan", "zd1211rw", "p54pci", "p54usb",
    "libertas_usb", "libertas_sdio", "usb8xxx", "wl12xx", "wl1251", "ath6kl_usb",
    "carl9170", "ar5523", "mwl8k", "virt_wifi",
]
# необязательные (если есть) — для VirtualBox и др.
OPTIONAL_ROOTS = ["vboxvideo", "vmwgfx", "qxl", "cirrus_qemu", "simpledrm"]


def modinfo_fields(data: bytes):
    fields = {}
    for part in data.split(b"\0"):
        if b"=" in part:
            k, v = part.split(b"=", 1)
            try:
                fields[k.decode("ascii", "replace")] = v.decode("utf-8", "replace")
            except Exception:
                pass
    return fields


def main():
    apk = sys.argv[1]
    out_dir = sys.argv[2]
    roots = sys.argv[3:] or ROOT_NAMES

    tf = tarfile.open(apk, "r:gz")
    mods = {}
    for m in tf.getmembers():
        if not m.name.endswith(".ko.gz"):
            continue
        raw = tf.extractfile(m).read()
        try:
            data = gzip.decompress(raw)
        except Exception as e:
            print("skip", m.name, e)
            continue
        info = modinfo_fields(data)
        name = info.get("name")
        if not name:
            base = m.name.rsplit("/", 1)[-1]
            name = base[:-6].replace("-", "_")
        deps = [d.strip().replace("-", "_") for d in info.get("depends", "").split(",") if d.strip()]
        mods[name] = {"path": m.name, "raw": gzip.decompress(raw), "deps": deps}

    print("total modules:", len(mods))
    # Раскрываем шаблоны вида "rtw88_*" в конкретные имена модулей.
    expanded = []
    for r in roots:
        r2 = r.replace("-", "_")
        if "*" in r2:
            prefix = r2.replace("*", "")
            hits = sorted(m for m in mods if m.startswith(prefix))
            if not hits:
                print("WARN: root pattern matched nothing:", r)
            expanded.extend(hits)
        elif r2 not in mods:
            print("WARN: root module not found:", r)
        else:
            expanded.append(r2)

    order = []
    seen = set()
    missing = set()

    def visit(name, stack=()):
        if name in seen:
            return
        if name in stack:
            return
        if name not in mods:
            missing.add(name)
            return
        for d in mods[name]["deps"]:
            visit(d, stack + (name,))
        seen.add(name)
        order.append(name)

    for r2 in expanded:
        visit(r2)

    print("missing deps:", sorted(missing))
    # записываем выбранные модули с сохранением относительных путей
    prefix = "lib/modules/"
    rels = []
    total = 0
    for name in order:
        p = mods[name]["path"]
        if p.startswith(prefix):
            rel = p[len(prefix):]
        else:
            rel = p
        # в ядре Alpine нет CONFIG_MODULE_DECOMPRESS — кладём уже распакованные .ko
        if rel.endswith(".gz"):
            rel = rel[:-3]
        dst = os.path.join(out_dir, rel)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        with open(dst, "wb") as f:
            f.write(mods[name]["raw"])
        total += len(mods[name]["raw"])
        rels.append(rel)

    with open(os.path.join(out_dir, "modules.order"), "w", encoding="utf-8") as f:
        for rel in rels:
            f.write(rel + "\n")
    print(f"selected {len(rels)} modules, {total/1024:.0f} KiB")
    for rel in rels:
        print("  ", rel)


if __name__ == "__main__":
    main()


