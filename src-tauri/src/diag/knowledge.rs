//! What the names and codes found in a diagnosis mean, and what to try for
//! each kind of problem. Texts are shown to the user (PT-PT).
//!
//! Bug check, exception and driver names are Microsoft's; the explanations are
//! the usual causes, not proof, and the UI presents them as such.

/// Part of the PC a clue points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Gpu,
    Memory,
    Cpu,
    Storage,
    Usb,
    Network,
    Audio,
    Power,
    /// Some driver, not clear which.
    Driver,
    /// Windows itself.
    System,
    /// Protection software: antivirus or anti-cheat.
    Security,
    /// Hardware monitoring and RGB tools.
    Monitoring,
}

/// What to try, cheapest first.
pub fn actions(area: Area) -> &'static [&'static str] {
    match area {
        Area::Gpu => &[
            "Tira qualquer overclock ou undervolt da gráfica e volta a testar.",
            "Reinstala o driver da gráfica de raiz: DDU em modo de segurança e depois a versão estável mais recente.",
            "Fecha overlays e gravadores (NVIDIA, Discord, RivaTuner, OBS) e testa sem eles.",
            "Confirma os cabos de alimentação da gráfica: bem encaixados e sem adaptadores.",
        ],
        Area::Memory => &[
            "Desliga o XMP/EXPO na BIOS e testa. É a causa mais comum de erros de memória.",
            "Corre o MemTest86 durante pelo menos uma passagem completa.",
            "Testa com um módulo de RAM de cada vez.",
        ],
        Area::Cpu => &[
            "Repõe a BIOS nas definições de origem, sem overclock, PBO ou undervolt.",
            "Atualiza a BIOS da placa-mãe.",
            "Confirma a temperatura do processador e o contacto do cooler.",
        ],
        Area::Storage => &[
            "Faz já uma cópia do que for importante.",
            "Vê o estado do disco (SMART) com o CrystalDiskInfo.",
            "Troca o cabo SATA ou o slot M.2 e atualiza o firmware do disco.",
        ],
        Area::Usb => &[
            "Baixa a taxa do rato e do teclado para 1000 Hz no software deles.",
            "Liga o volante, a base ou o headset diretamente à placa-mãe, sem hub.",
            "Desliga os aparelhos USB um a um e repete o teste, para encontrar o culpado.",
            "Atualiza os drivers do chipset no site do fabricante da placa-mãe.",
        ],
        Area::Network => &[
            "Atualiza o driver da placa de rede no site do fabricante da placa-mãe.",
            "Testa por cabo em vez de Wi-Fi, ou desliga a rede por um momento e compara.",
        ],
        Area::Audio => &[
            "Atualiza o driver de som no site do fabricante da placa-mãe.",
            "Desliga os efeitos de som (Nahimic, Sonic Studio, DTS) e testa.",
        ],
        Area::Power => &[
            "Usa um plano de energia de alto desempenho enquanto jogas.",
            "Atualiza a BIOS e os drivers do chipset.",
        ],
        Area::Driver => &[
            "Atualiza os drivers da gráfica, rede, som e chipset.",
            "Desinstala programas que instalam drivers: RGB, monitorização, antivírus de terceiros.",
            "Se começou há pouco tempo, usa um ponto de restauro anterior.",
        ],
        Area::System => &[
            "Instala as atualizações do Windows.",
            "Repara os ficheiros do sistema: abre o Terminal como administrador e corre sfc /scannow.",
        ],
        Area::Security => &[
            "Repete o teste com o antivírus de terceiros desinstalado.",
            "Atualiza ou reinstala o anti-cheat a partir da pasta do jogo.",
        ],
        Area::Monitoring => &[
            "Fecha os programas de monitorização e RGB e repete o teste.",
            "Se fizer diferença, aumenta o intervalo de leitura desses programas para 2 segundos ou mais.",
        ],
    }
}

pub struct BugCheck {
    pub name: &'static str,
    pub area: Area,
    pub meaning: &'static str,
}

/// Stop codes seen on gaming PCs. Unknown ones still show their number.
pub fn bug_check(code: u32) -> Option<BugCheck> {
    use Area::*;
    let (name, area, meaning) = match code {
        0x0A => ("IRQL_NOT_LESS_OR_EQUAL", Driver, "Um driver mexeu em memória que não era dele. Também acontece com RAM instável."),
        0x19 => ("BAD_POOL_HEADER", Driver, "Um driver estragou memória do Windows."),
        0x1A => ("MEMORY_MANAGEMENT", Memory, "Erro na gestão da memória. Quase sempre RAM instável ou com defeito."),
        0x1E => ("KMODE_EXCEPTION_NOT_HANDLED", Driver, "Um driver teve um erro que o Windows não conseguiu tratar."),
        0x24 => ("NTFS_FILE_SYSTEM", Storage, "Erro no sistema de ficheiros ou no disco."),
        0x3B => ("SYSTEM_SERVICE_EXCEPTION", Driver, "Um driver, muitas vezes o da gráfica, teve um erro."),
        0x50 => ("PAGE_FAULT_IN_NONPAGED_AREA", Memory, "O Windows procurou dados na memória e não os encontrou: RAM ou driver."),
        0x77 | 0x7A => ("KERNEL_DATA_INPAGE_ERROR", Storage, "O Windows não conseguiu ler do disco."),
        0x7E => ("SYSTEM_THREAD_EXCEPTION_NOT_HANDLED", Driver, "Um driver teve um erro que o Windows não conseguiu tratar."),
        0x7F => ("UNEXPECTED_KERNEL_MODE_TRAP", Memory, "Falha de hardware, normalmente RAM ou overclock."),
        0x9C | 0x124 => ("WHEA_UNCORRECTABLE_ERROR", Cpu, "O próprio hardware comunicou uma falha: processador, tensão, temperatura ou PCIe."),
        0x9F => ("DRIVER_POWER_STATE_FAILURE", Driver, "Um driver não respondeu ao mudar de estado de energia."),
        0xBE => ("ATTEMPTED_WRITE_TO_READONLY_MEMORY", Driver, "Um driver tentou escrever onde não podia."),
        0xC2 => ("BAD_POOL_CALLER", Driver, "Um driver usou mal a memória do Windows."),
        0xC5 => ("DRIVER_CORRUPTED_EXPOOL", Driver, "Um driver estragou memória do Windows."),
        0xD1 => ("DRIVER_IRQL_NOT_LESS_OR_EQUAL", Driver, "Um driver mexeu em memória que não era dele."),
        0xEF => ("CRITICAL_PROCESS_DIED", Storage, "Um processo essencial do Windows parou: ficheiros danificados ou disco com problemas."),
        0xF4 => ("CRITICAL_OBJECT_TERMINATION", Storage, "Um processo essencial do Windows parou, muitas vezes porque o disco deixou de responder."),
        0xF7 => ("DRIVER_OVERRAN_STACK_BUFFER", Driver, "Um driver escreveu fora do seu espaço."),
        0xFC => ("ATTEMPTED_EXECUTE_OF_NOEXECUTE_MEMORY", Driver, "Um driver tentou executar memória protegida."),
        0x101 => ("CLOCK_WATCHDOG_TIMEOUT", Cpu, "Um núcleo do processador deixou de responder: overclock, tensão ou BIOS."),
        0x109 => ("CRITICAL_STRUCTURE_CORRUPTION", Memory, "Dados do Windows foram estragados na memória: RAM ou driver."),
        0x10E => ("VIDEO_MEMORY_MANAGEMENT_INTERNAL", Gpu, "Erro na gestão da memória da gráfica."),
        0x113 => ("VIDEO_DXGKRNL_FATAL_ERROR", Gpu, "Erro grave no sistema gráfico."),
        0x116 | 0x117 => ("VIDEO_TDR_FAILURE", Gpu, "A gráfica deixou de responder e o Windows não a conseguiu recuperar."),
        0x119 => ("VIDEO_SCHEDULER_INTERNAL_ERROR", Gpu, "Erro grave a gerir o trabalho da gráfica."),
        0xEA => ("THREAD_STUCK_IN_DEVICE_DRIVER", Gpu, "O driver da gráfica ficou preso."),
        0x12B => ("FAULTY_HARDWARE_CORRUPTED_PAGE", Memory, "O Windows encontrou dados estragados na RAM."),
        0x133 => ("DPC_WATCHDOG_VIOLATION", Driver, "Um driver bloqueou o processador durante demasiado tempo: disco, gráfica ou rede."),
        0x139 => ("KERNEL_SECURITY_CHECK_FAILURE", Driver, "Dados do Windows foram estragados por um driver ou por RAM instável."),
        0x13A => ("KERNEL_MODE_HEAP_CORRUPTION", Driver, "Um driver, muitas vezes o da gráfica, estragou memória do Windows."),
        0x141 => ("VIDEO_ENGINE_TIMEOUT_DETECTED", Gpu, "Uma parte da gráfica deixou de responder a tempo."),
        0x144 => ("BUGCODE_USB3_DRIVER", Usb, "Erro no controlador USB 3."),
        0x154 => ("UNEXPECTED_STORE_EXCEPTION", Storage, "Erro a ler memória comprimida ou do disco."),
        0x1A8 | 0x1B8 => ("VIDEO_DXGKRNL_LIVEDUMP", Gpu, "Erro no sistema gráfico."),
        _ => return None,
    };
    Some(BugCheck { name, area, meaning })
}

pub struct Exception {
    pub meaning: &'static str,
    /// Set when the code itself points somewhere.
    pub area: Option<Area>,
}

/// NTSTATUS and DXGI codes a game can die with. `None`: not an error code.
pub fn exception(code: u32) -> Option<Exception> {
    use Area::*;
    let (meaning, area) = match code {
        0xC000_0005 => ("acesso inválido à memória", None),
        0xC000_0006 => ("não conseguiu ler um ficheiro do disco", Some(Storage)),
        0xC000_0017 | 0xC000_009A | 0xC000_012D => ("memória esgotada", Some(Memory)),
        0xC000_001D => ("instrução inválida para o processador", Some(Cpu)),
        0xC000_0096 => ("instrução não permitida", Some(Cpu)),
        0xC000_00FD => ("pilha esgotada", None),
        0xC000_007B => ("ficheiro do jogo danificado ou da versão errada", None),
        0xC000_0135 => ("falta um ficheiro DLL", None),
        0xC000_0142 => ("um ficheiro DLL não arrancou", None),
        0xC000_0374 => ("memória do jogo corrompida", None),
        0xC000_0409 => ("o jogo detetou um erro grave e fechou-se", None),
        0xC000_041D => ("erro dentro de uma função do Windows", None),
        0xC000_0420 | 0x8000_0003 => ("erro fatal do motor do jogo", None),
        0xE06D_7363 => ("erro de C++ que o jogo não tratou", None),
        0xE043_4352 => ("erro de .NET que o jogo não tratou", None),
        0x887A_0005 => ("a gráfica foi desligada do jogo", Some(Gpu)),
        0x887A_0006 => ("a gráfica deixou de responder", Some(Gpu)),
        0x887A_0007 => ("a gráfica foi reiniciada", Some(Gpu)),
        0x887A_0020 => ("erro interno do driver da gráfica", Some(Gpu)),
        // Any other error-severity NTSTATUS, except the ones used to end a process on purpose.
        0xC000_013A | 0xCFFF_FFFF => return None,
        c if c >> 28 == 0xC => ("erro não tratado", None),
        _ => return None,
    };
    Some(Exception { meaning, area })
}

/// Who owns the file a game crashed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Culprit {
    GpuDriver,
    /// DirectX and Vulkan: usually the messenger of a GPU problem.
    Graphics,
    Overlay(&'static str),
    AntiCheat,
    /// Generic Windows libraries: they say nothing about the cause.
    Windows,
    /// The game or a library it ships.
    Game,
}

pub fn module_culprit(module: &str) -> Culprit {
    let m = module.to_lowercase();
    let starts = |list: &[&str]| list.iter().any(|p| m.starts_with(p));
    if starts(&[
        "nvwgf2", "nvoglv", "nvd3dum", "nvgpucomp", "nvldumd", "nvlddmkm", "nvrtum", "amdxc", "amdxx", "atidxx", "atiumd",
        "amdvlk", "atio6axx", "aticfx", "igd10", "igd11", "igd12", "igc64", "igxelpicd", "igvk",
    ]) {
        return Culprit::GpuDriver;
    }
    const OVERLAYS: &[(&str, &str)] = &[
        ("rtsshooks", "RivaTuner"),
        ("gameoverlayrenderer", "Steam"),
        ("discordhook", "Discord"),
        ("discord_", "Discord"),
        ("nvspcap", "NVIDIA"),
        ("nvcamera", "NVIDIA"),
        ("graphics-hook", "OBS"),
        ("medal", "Medal"),
        ("ow-graphics-hook", "Overwolf"),
        ("reshade", "ReShade"),
        ("specialk", "Special K"),
        ("eosovh", "Epic Games"),
        ("igo64", "EA app"),
        ("bdcam", "Bandicam"),
        ("fraps", "Fraps"),
    ];
    if let Some((_, name)) = OVERLAYS.iter().find(|(p, _)| m.starts_with(p)) {
        return Culprit::Overlay(name);
    }
    if starts(&["d3d", "dxgi", "dxcore", "vulkan-1", "opengl32"]) {
        return Culprit::Graphics;
    }
    if starts(&["easyanticheat", "beclient", "vgc", "vgk", "faceit"]) {
        return Culprit::AntiCheat;
    }
    if starts(&[
        "ntdll", "kernelbase", "kernel32", "ucrtbase", "msvcp", "vcruntime", "msvcrt", "combase", "user32", "win32u", "gdi32",
        "clr.dll", "coreclr", "unknown",
    ]) {
        return Culprit::Windows;
    }
    Culprit::Game
}

/// Which part of the PC a kernel driver belongs to, and what to call it.
pub fn driver(name: &str) -> (Area, Option<&'static str>) {
    use Area::*;
    let n = name.to_lowercase();
    const EXACT: &[(&str, Area, &str)] = &[
        ("nvlddmkm.sys", Gpu, "driver da gráfica NVIDIA"),
        ("amdkmdag.sys", Gpu, "driver da gráfica AMD"),
        ("atikmdag.sys", Gpu, "driver da gráfica AMD"),
        ("dxgkrnl.sys", Gpu, "sistema gráfico do Windows (DirectX)"),
        ("dxgmms2.sys", Gpu, "sistema gráfico do Windows (DirectX)"),
        ("wdf01000.sys", Usb, "drivers de USB e periféricos"),
        ("usbxhci.sys", Usb, "controlador USB"),
        ("usbport.sys", Usb, "controlador USB"),
        ("ucx01000.sys", Usb, "controlador USB"),
        ("usbhub3.sys", Usb, "hub USB"),
        ("usbccgp.sys", Usb, "aparelhos USB"),
        ("hidclass.sys", Usb, "rato, teclado e comandos"),
        ("hidusb.sys", Usb, "rato, teclado e comandos"),
        ("ndis.sys", Network, "placa de rede"),
        ("tcpip.sys", Network, "rede do Windows"),
        ("afd.sys", Network, "rede do Windows"),
        ("netio.sys", Network, "rede do Windows"),
        ("storport.sys", Storage, "discos"),
        ("stornvme.sys", Storage, "discos NVMe"),
        ("storahci.sys", Storage, "discos SATA"),
        ("classpnp.sys", Storage, "discos"),
        ("ntfs.sys", Storage, "sistema de ficheiros"),
        ("ataport.sys", Storage, "discos SATA"),
        ("hdaudbus.sys", Audio, "som"),
        ("hdaudio.sys", Audio, "som"),
        ("portcls.sys", Audio, "som"),
        ("rtkvhd64.sys", Audio, "som Realtek"),
        ("usbaudio.sys", Audio, "som por USB"),
        ("usbaudio2.sys", Audio, "som por USB"),
        ("acpi.sys", Power, "gestão de energia da placa-mãe"),
        ("intelppm.sys", Power, "gestão de energia do processador"),
        ("amdppm.sys", Power, "gestão de energia do processador"),
        ("processr.sys", Power, "gestão de energia do processador"),
        ("ntoskrnl.exe", System, "núcleo do Windows"),
        ("hal.dll", System, "núcleo do Windows"),
        ("wdfilter.sys", Security, "Windows Defender"),
        ("vgk.sys", Security, "anti-cheat Vanguard"),
        ("bedaisy.sys", Security, "anti-cheat BattlEye"),
        ("faceit.sys", Security, "anti-cheat FACEIT"),
        ("rtcore64.sys", Monitoring, "MSI Afterburner"),
        ("winring0x64.sys", Monitoring, "monitorização de hardware"),
        ("rsplll64.sys", Monitoring, "LatencyMon"),
    ];
    if let Some((_, area, label)) = EXACT.iter().find(|(e, ..)| *e == n) {
        return (*area, Some(label));
    }
    const PREFIX: &[(&str, Area, &str)] = &[
        ("igdkmd", Gpu, "driver da gráfica Intel"),
        ("easyanticheat", Security, "Easy Anti-Cheat"),
        ("netwtw", Network, "Wi-Fi Intel"),
        ("rtwlan", Network, "Wi-Fi Realtek"),
        ("mtkwl", Network, "Wi-Fi MediaTek"),
        ("rt640", Network, "placa de rede Realtek"),
        ("rt25", Network, "placa de rede Realtek"),
        ("rt68", Network, "placa de rede Realtek"),
        ("e1d", Network, "placa de rede Intel"),
        ("e1r", Network, "placa de rede Intel"),
        ("e2f", Network, "placa de rede Intel"),
        ("iastor", Storage, "discos (Intel RST)"),
        ("bth", Usb, "Bluetooth"),
        ("ibtusb", Usb, "Bluetooth Intel"),
        ("asio", Monitoring, "software da ASUS"),
        ("gdrv", Monitoring, "software da Gigabyte"),
    ];
    match PREFIX.iter().find(|(p, ..)| n.starts_with(p)) {
        Some((_, area, label)) => (*area, Some(label)),
        None => (Driver, None),
    }
}

/// Friendly names of Windows processes that are known to eat CPU mid-game.
pub fn process_label(exe: &str) -> Option<&'static str> {
    Some(match exe.to_lowercase().as_str() {
        "msmpeng.exe" => "Windows Defender",
        "searchindexer.exe" | "searchprotocolhost.exe" => "Indexação do Windows",
        "tiworker.exe" | "trustedinstaller.exe" | "wuauclt.exe" | "usoclient.exe" => "Windows Update",
        "compattelrunner.exe" => "Telemetria do Windows",
        "audiodg.exe" => "Som do Windows",
        "dwm.exe" => "Ambiente gráfico do Windows",
        "system" => "Núcleo do Windows",
        "memory compression" => "Compressão de memória do Windows",
        "svchost.exe" => "Serviços do Windows",
        "gamebar.exe" | "gamebarpresencewriter.exe" => "Xbox Game Bar",
        "msiafterburner.exe" => "MSI Afterburner",
        "rtss.exe" => "RivaTuner",
        "signalrgb.exe" => "SignalRGB",
        "armourycrate.service.exe" | "armourycrate.usersessionhelper.exe" => "Armoury Crate",
        "nvcontainer.exe" | "nvidia overlay.exe" => "NVIDIA App",
        _ => return crate::tweaks::processes::label(exe),
    })
}

/// Part of Windows: it must not be closed, only kept from working at the wrong time.
pub fn is_windows_process(exe: &str) -> bool {
    const PARTS: &[&str] = &[
        "msmpeng.exe", "searchindexer.exe", "searchprotocolhost.exe", "tiworker.exe", "trustedinstaller.exe", "wuauclt.exe",
        "usoclient.exe", "compattelrunner.exe", "audiodg.exe", "dwm.exe", "system", "registry", "memory compression", "svchost.exe",
        "csrss.exe", "wininit.exe", "services.exe", "lsass.exe", "explorer.exe", "wmiprvse.exe", "ntoskrnl.exe", "taskhostw.exe",
        "runtimebroker.exe", "sihost.exe", "fontdrvhost.exe", "smss.exe", "winlogon.exe",
    ];
    PARTS.contains(&exe.to_lowercase().as_str())
}

/// Intel's 13th/14th generation desktop processors sold before the 0x12B
/// microcode could degrade and become unstable (Intel's "Vmin Shift" notice).
pub fn intel_vmin_shift(cpu: &str) -> bool {
    let c = cpu.to_uppercase();
    if !c.contains("INTEL") {
        return false;
    }
    // Desktop i5-13600/14600 and up. Laptop parts (H, HX, P, U) are not affected.
    let Some(model) = c.split(['-', ' ']).find(|w| {
        let digits: String = w.chars().take_while(char::is_ascii_digit).collect();
        digits.len() == 5 && (digits.starts_with("13") || digits.starts_with("14"))
    }) else {
        return false;
    };
    let number: u32 = model.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0) % 1000;
    let suffix = model.trim_start_matches(|c: char| c.is_ascii_digit());
    number >= 600 && !suffix.starts_with(['H', 'P', 'U'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bug_checks() {
        assert_eq!(bug_check(0x116).unwrap().area, Area::Gpu);
        assert_eq!(bug_check(0x1A).unwrap().area, Area::Memory);
        assert_eq!(bug_check(0x124).unwrap().area, Area::Cpu);
        assert!(bug_check(0xDEAD).is_none());
    }

    #[test]
    fn exit_codes_that_are_errors() {
        assert_eq!(exception(0x887A_0006).unwrap().area, Some(Area::Gpu));
        assert!(exception(0xC000_0005).unwrap().area.is_none());
        assert!(exception(0xC000_1234).is_some());
        for fine in [0, 1, 3, 0xC000_013A, 0x4001_0004, 0xCFFF_FFFF] {
            assert!(exception(fine).is_none(), "{fine:#x}");
        }
    }

    #[test]
    fn crash_modules() {
        assert_eq!(module_culprit("nvwgf2umx.dll"), Culprit::GpuDriver);
        assert_eq!(module_culprit("amdxc64.dll"), Culprit::GpuDriver);
        assert_eq!(module_culprit("RTSSHooks64.dll"), Culprit::Overlay("RivaTuner"));
        assert_eq!(module_culprit("DXGI.dll"), Culprit::Graphics);
        assert_eq!(module_culprit("ntdll.dll"), Culprit::Windows);
        assert_eq!(module_culprit("acs.exe"), Culprit::Game);
        assert_eq!(module_culprit("UnityPlayer.dll"), Culprit::Game);
    }

    #[test]
    fn driver_areas() {
        assert_eq!(driver("nvlddmkm.sys").0, Area::Gpu);
        assert_eq!(driver("Wdf01000.sys").0, Area::Usb);
        assert_eq!(driver("Netwtw14.sys").0, Area::Network);
        assert_eq!(driver("whatever.sys"), (Area::Driver, None));
    }

    #[test]
    fn nobody_is_told_to_close_windows() {
        assert!(is_windows_process("MsMpEng.exe") && is_windows_process("System"));
        assert!(!is_windows_process("chrome.exe"));
    }

    #[test]
    fn affected_intel_models() {
        for yes in ["13th Gen Intel(R) Core(TM) i9-13900K", "Intel(R) Core(TM) i7-14700KF", "13th Gen Intel(R) Core(TM) i5-13600K"] {
            assert!(intel_vmin_shift(yes), "{yes}");
        }
        for no in [
            "12th Gen Intel(R) Core(TM) i9-12900K",
            "13th Gen Intel(R) Core(TM) i5-13400F",
            "13th Gen Intel(R) Core(TM) i7-13700H",
            "Intel(R) Core(TM) i9-14900HX",
            "AMD Ryzen 7 7800X3D 8-Core Processor",
            "Intel(R) Core(TM) Ultra 9 285K",
        ] {
            assert!(!intel_vmin_shift(no), "{no}");
        }
    }

    #[test]
    fn every_area_has_something_to_try() {
        use Area::*;
        for a in [Gpu, Memory, Cpu, Storage, Usb, Network, Audio, Power, Driver, System, Security, Monitoring] {
            assert!(!actions(a).is_empty());
        }
    }
}
