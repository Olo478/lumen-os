#!/usr/bin/env python3
"""Быстрый бисект конфигурации ВМ VMware: какие строки .vmx ломают загрузку Lumen OS.

Запускает ВМ через vmrun nogui, ждёт и смотрит в vmware.log строку
"Guest reported SVGA driver" (её появление = гость дошёл до рабочего стола).
"""
import os
import shutil
import subprocess
import sys
import time

VMRUN = r"C:\Program Files\VMware\VMware Workstation\vmrun.exe"
CHAT = r"C:\Users\USER\Documents\MultiTool\HomeChats\Chat-11"
BASE_DIR = os.path.join(CHAT, "vmtest2")
WORK = os.path.join(CHAT, "vmtest4")
DISK_SRC = os.path.join(BASE_DIR, "disk.vmdk")
ISO = os.path.join(CHAT, "lumen-os", "out", "lumen-os.iso")

BASE_VMX = """.encoding = "UTF-8"
config.version = "8"
virtualHW.version = "22"
displayName = "bisect"
guestOS = "other-64"
memsize = "4096"
numvcpus = "1"
cpuid.coresPerSocket = "1"
firmware = "bios"
hpet0.present = "TRUE"
vmci0.present = "TRUE"
ide0:0.fileName = "disk.vmdk"
ide0:0.present = "TRUE"
ide1:0.deviceType = "cdrom-image"
ide1:0.fileName = "%ISO%"
ide1:0.present = "TRUE"
ethernet0.present = "TRUE"
ethernet0.connectionType = "nat"
ethernet0.virtualDev = "e1000"
ethernet0.addressType = "generated"
sound.present = "TRUE"
sound.autoDetect = "TRUE"
svga.vramSize = "268435456"
floppy0.present = "FALSE"
""".replace("%ISO%", ISO)

GROUPS = {
    "pciBridge": """,
pciBridge0.present = "TRUE"
pciBridge4.present = "TRUE"
pciBridge4.virtualDev = "pcieRootPort"
pciBridge4.functions = "8"
pciBridge5.present = "TRUE"
pciBridge5.virtualDev = "pcieRootPort"
pciBridge5.functions = "8"
pciBridge6.present = "TRUE"
pciBridge6.virtualDev = "pcieRootPort"
pciBridge6.functions = "8"
pciBridge7.present = "TRUE"
pciBridge7.virtualDev = "pcieRootPort"
pciBridge7.functions = "8"
pciBridge0.pciSlotNumber = "17"
pciBridge4.pciSlotNumber = "21"
pciBridge5.pciSlotNumber = "22"
pciBridge6.pciSlotNumber = "23"
pciBridge7.pciSlotNumber = "24"
""",
    "nvram": '\nnvram = "nvram.bin"\n',
    "vmotion": """,
vmotion.checkpointFBSize = "134217728"
vmotion.checkpointSVGAPrimarySize = "268435456"
vmotion.svga.mobMaxSize = "268435456"
vmotion.svga.graphicsMemoryKB = "262144"
""",
    "numa": """,
numa.autosize.cookie = "10012"
numa.autosize.vcpu.maxPerVirtualNode = "1"
""",
    "physbits": '\nmonitor.phys_bits_used = "45"\n',
    "soundfile": '\nsound.fileName = "-1"\n',
    "extcfg": '\nextendedConfigFile = "bisect.vmxf"\n',
    "vmxstats": '\nvmxstats.filename = "bisect.scoreboard"\n',
    "ids": """,
uuid.bios = "56 4d aa aa 11 22 33 44-55 66 77 88 99 aa bb cc"
uuid.location = "56 4d aa aa 11 22 33 44-55 66 77 88 99 aa bb cc"
vmci0.id = "1274696353"
ethernet0.generatedAddress = "00:0c:29:aa:bb:cc"
ethernet0.generatedAddressOffset = "0"
""",
    "powerblock": """,
powerType.powerOff = "soft"
powerType.powerOn = "soft"
powerType.suspend = "soft"
powerType.reset = "soft"
virtualHW.productCompatibility = "hosted"
tools.syncTime = "FALSE"
vm.createDate = "1798401196000000"
""",
    "slots": """,
ethernet0.pciSlotNumber = "32"
sound.pciSlotNumber = "33"
""",
    "redo": '\nide0:0.redo = ""\n',
    "state": """,
vm.lastPowerRequestTimestamp = "1798401201031000"
cleanShutdown = "TRUE"
softPowerOff = "FALSE"
""",
    "serial": """
serial0.present = "TRUE"
serial0.fileType = "file"
serial0.fileName = "serial0.log"
serial0.tryNoRxLoss = "FALSE"
""",
}


def run_case(tag, groups, wait=16.0):
    d = os.path.join(WORK, tag)
    if os.path.isdir(d):
        shutil.rmtree(d)
    os.makedirs(d)
    shutil.copyfile(DISK_SRC, os.path.join(d, "disk.vmdk"))
    vmx = BASE_VMX
    for g in groups:
        vmx += GROUPS[g]
    vmx_path = os.path.join(d, "bisect.vmx")
    with open(vmx_path, "w", encoding="ascii") as f:
        f.write(vmx)
    subprocess.run([VMRUN, "-T", "ws", "start", vmx_path, "nogui"], capture_output=True)
    time.sleep(wait)
    hits = 0
    log = os.path.join(d, "vmware.log")
    serial = os.path.join(d, "serial0.log")
    serial_ok = False
    if os.path.exists(log):
        with open(log, "r", encoding="utf-8", errors="replace") as f:
            hits = sum(1 for l in f if "Guest reported SVGA driver" in l)
    if os.path.exists(serial):
        with open(serial, "r", encoding="utf-8", errors="replace") as f:
            serial_ok = "desktop ready" in f.read()
    subprocess.run([VMRUN, "-T", "ws", "stop", vmx_path, "hard"], capture_output=True)
    time.sleep(1.5)
    print(f"[{tag}] groups={','.join(groups) or '-'} -> svga_reported={hits} serial_desktop={serial_ok}")
    return hits > 0


def main():
    args = sys.argv[1:]
    if not args:
        print("usage: vm_bisect.py <tag> [group ...]")
        return
    run_case(args[0], args[1:])


if __name__ == "__main__":
    main()

