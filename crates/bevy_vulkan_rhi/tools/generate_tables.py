#!/usr/bin/env python3
"""Generates the extension, feature-struct, format and command tables in
crates/bevy_vulkan_rhi/src/capabilities/generated/ from the Vulkan registry
that ash 0.38 was built from (Vulkan-Headers v1.3.281).

Reads vk.xml (downloaded, or given with --vk-xml) and checks its SHA-256
before parsing it. Writes one Rust file per vendor (split when long), the
feature structs, the formats, the commands (compiled only for tests, which
check the crate covers them) and mod.rs, each formatted with rustfmt. With
--check it writes nothing and exits 1 when the checked-in files differ.

The tables name ash's own constants (ash::khr::swapchain::NAME and the
like), so the compiler checks them against the ash version in use.

Usage: generate_tables.py [--vk-xml PATH] [--check]
"""

import argparse
import hashlib
import re
import subprocess
import sys
import urllib.request
import xml.etree.ElementTree as ET
from dataclasses import dataclass
from pathlib import Path

HEADERS_TAG = "v1.3.281"
VK_XML_URL = (
    "https://raw.githubusercontent.com/KhronosGroup/Vulkan-Headers/"
    f"{HEADERS_TAG}/registry/vk.xml"
)
VK_XML_SHA256 = "96e57e5d5713be1384eb6aa1fe41e1539512217507af182367810c8988cc719a"
CRATE_DIR = Path(__file__).resolve().parent.parent
OUTPUT_DIR = CRATE_DIR / "src/capabilities/generated"
# Bevy's rustfmt.toml, so generated files match `cargo fmt`.
RUSTFMT_CONFIG = CRATE_DIR.parent.parent / "rustfmt.toml"
# Keeps each generated file under the repo's 500-line guideline after rustfmt.
MAX_FILE_LINES = 480
DOWNLOAD_TIMEOUT_SECONDS = 60

# Dependencies the pinned registry gets wrong: its text, then what the
# registry says since (as of header version 363). VK_KHR_present_id2, which
# would do for VK_NV_low_latency2 too, isn't in the pinned registry.
CORRECTED_DEPENDS = {
    "VK_KHR_present_id": (
        "VK_KHR_swapchain+VK_KHR_get_physical_device_properties2,VK_VERSION_1_1",
        "VK_KHR_swapchain+(VK_KHR_get_physical_device_properties2,VK_VERSION_1_1)",
    ),
    "VK_EXT_image_compression_control_swapchain": (
        "VK_EXT_image_compression_control",
        "VK_EXT_image_compression_control+VK_KHR_swapchain",
    ),
    "VK_NV_low_latency2": (
        "VK_VERSION_1_2,VK_KHR_timeline_semaphore",
        "(VK_VERSION_1_2,VK_KHR_timeline_semaphore)+VK_KHR_present_id",
    ),
}

PLATFORMS = {
    "android": "Android",
    "directfb": "DirectFb",
    "fuchsia": "Fuchsia",
    "ggp": "Ggp",
    "ios": "Ios",
    "macos": "MacOs",
    "metal": "Metal",
    "provisional": "Provisional",
    "screen": "Screen",
    "vi": "Vi",
    "wayland": "Wayland",
    "win32": "Win32",
    "xcb": "Xcb",
    "xlib": "Xlib",
    "xlib_xrandr": "XlibXrandr",
}


@dataclass
class Extension:
    name: str
    kind: str
    depends: str | None
    promoted_to: str | None
    deprecated_by: str | None
    obsoleted_by: str | None
    platform: str | None
    provisional: bool


@dataclass
class FeatureStruct:
    c_name: str
    members: list[str]
    providers: list[str]


@dataclass
class CommandSet:
    provider: str
    commands: list[str]


@dataclass
class Format:
    name: str
    compatibility_class: str
    block_size: int
    block_extent: list[int]
    numeric_formats: set[str]
    planes: list[str]


def fetch_vk_xml(path: Path | None) -> bytes:
    if path is not None:
        data = path.read_bytes()
    else:
        with urllib.request.urlopen(VK_XML_URL, timeout=DOWNLOAD_TIMEOUT_SECONDS) as response:
            data = response.read()
    digest = hashlib.sha256(data).hexdigest()
    if digest != VK_XML_SHA256:
        sys.exit(f"vk.xml SHA-256 is {digest}, expected {VK_XML_SHA256}")
    return data


def is_vulkan(element: ET.Element) -> bool:
    return "vulkan" in element.get("supported", "").split(",")


def corrected_depends(name: str, depends: str | None) -> str | None:
    """`depends`, the registry's text for extension `name`, or its correction."""
    if name not in CORRECTED_DEPENDS:
        return depends
    expected, corrected = CORRECTED_DEPENDS[name]
    if depends != expected:
        sys.exit(f"{name} now depends on {depends!r}; review its correction")
    return corrected


def read_extensions(root: ET.Element) -> list[Extension]:
    extensions = []
    for element in root.iter("extension"):
        if not is_vulkan(element):
            continue
        extensions.append(
            Extension(
                name=element.get("name"),
                kind=element.get("type"),
                depends=corrected_depends(element.get("name"), element.get("depends")),
                promoted_to=element.get("promotedto"),
                deprecated_by=element.get("deprecatedby"),
                obsoleted_by=element.get("obsoletedby"),
                platform=element.get("platform"),
                provisional=element.get("provisional") == "true",
            )
        )
    return extensions


def read_formats(root: ET.Element) -> list[Format]:
    return [
        Format(
            name=element.get("name"),
            compatibility_class=element.get("class"),
            block_size=int(element.get("blockSize")),
            block_extent=[
                int(size) for size in element.get("blockExtent", "1,1,1").split(",")
            ],
            numeric_formats={
                component.get("numericFormat")
                for component in element.findall("component")
            },
            planes=[plane.get("compatible") for plane in element.findall("plane")],
        )
        for element in root.findall("formats/format")
    ]


def type_aliases(root: ET.Element) -> dict[str, str]:
    return {
        element.get("name"): element.get("alias")
        for element in root.iter("type")
        if element.get("alias") is not None
    }


def type_providers(root: ET.Element) -> dict[str, list[str]]:
    """For each type a Vulkan core version or extension requires, those providers
    as Rust `Provider` expressions. Aliases count for the type they alias."""
    aliases = type_aliases(root)
    providers: dict[str, list[str]] = {}

    def add(parent: ET.Element, provider: str) -> None:
        for required in parent.iter("type"):
            name = aliases.get(required.get("name"), required.get("name"))
            if provider not in providers.setdefault(name, []):
                providers[name].append(provider)

    # Core versions name their APIs in `api`; extensions use `supported`.
    for feature in root.iter("feature"):
        if "vulkan" in feature.get("api").split(","):
            add(feature, f"Provider::Core({version_constant(feature.get('name'))})")
    for extension in root.iter("extension"):
        if is_vulkan(extension):
            name = extension.get("name")
            add(extension, f"Provider::Extension({ash_module(name)}::NAME)")
    return {name: found for name, found in providers.items() if found}


def read_feature_structs(root: ET.Element) -> list[FeatureStruct]:
    providers = type_providers(root)
    structs = []
    for element in root.iter("type"):
        name = element.get("name")
        extends = element.get("structextends", "").split(",")
        if element.get("category") != "struct" or "VkPhysicalDeviceFeatures2" not in extends:
            continue
        if element.get("alias") is not None or name not in providers:
            continue
        structs.append(FeatureStruct(name, bool32_members(element), providers[name]))
    return sorted(structs, key=lambda struct: struct.c_name)


def ash_command(command: str) -> str:
    """vkCmdBindVertexBuffers2EXT -> cmd_bind_vertex_buffers2_ext."""
    name = command.removeprefix("vk")
    name = re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", name)
    name = re.sub(r"([A-Z])([A-Z][a-z])", r"\1_\2", name)
    return name.lower()


def required_commands(parent: ET.Element) -> list[str]:
    """The commands a core version or extension requires, once each."""
    names = [
        ash_command(command.get("name"))
        for require in parent.findall("require")
        if require.get("api") != "vulkansc"
        for command in require.findall("command")
    ]
    return list(dict.fromkeys(names))


def read_command_sets(root: ET.Element) -> list[CommandSet]:
    sets = []
    for feature in root.iter("feature"):
        if "vulkan" in feature.get("api").split(","):
            provider = f"Provider::Core({version_constant(feature.get('name'))})"
            sets.append(CommandSet(provider, required_commands(feature)))
    for extension in sorted(root.iter("extension"), key=lambda e: e.get("name")):
        if is_vulkan(extension):
            provider = f"Provider::Extension({ash_module(extension.get('name'))}::NAME)"
            sets.append(CommandSet(provider, required_commands(extension)))
    return [found for found in sets if found.commands]


def core_feature_members(root: ET.Element) -> list[str]:
    for element in root.iter("type"):
        if element.get("name") == "VkPhysicalDeviceFeatures":
            return bool32_members(element)
    sys.exit("vk.xml has no VkPhysicalDeviceFeatures")


def bool32_members(struct: ET.Element) -> list[str]:
    """Member names after sType and pNext; fails unless every one is a VkBool32."""
    members = []
    for member in struct.findall("member"):
        if member.get("api") == "vulkansc":
            continue
        name = member.findtext("name")
        if name in ("sType", "pNext"):
            continue
        member_type = member.findtext("type")
        if member_type != "VkBool32":
            sys.exit(f"{struct.get('name')}.{name} is {member_type}, not VkBool32")
        members.append(name)
    return members


def ash_module(extension: str) -> str:
    """VK_KHR_swapchain -> ash::khr::swapchain; a leading digit gets an underscore."""
    _, vendor, rest = extension.split("_", 2)
    rest = rest.lower()
    if rest[0].isdigit():
        rest = "_" + rest
    return f"ash::{vendor.lower()}::{rest}"


def version_constant(token: str) -> str:
    """VK_VERSION_1_2 -> vk::API_VERSION_1_2."""
    return "vk::API_" + token.removeprefix("VK_")


def reference(token: str, known: set[str]) -> str:
    if token.startswith("VK_VERSION_"):
        return f"Depends::Version({version_constant(token)})"
    if token not in known:
        sys.exit(f"depends names {token}, which isn't a Vulkan extension")
    return f"Depends::Extension({ash_module(token)}::NAME)"


def tokenize(expression: str) -> list[str]:
    tokens, current = [], ""
    for char in expression:
        if char in "+,()":
            if current:
                tokens.append(current)
            tokens.append(char)
            current = ""
        else:
            current += char
    if current:
        tokens.append(current)
    return tokens


def parse_depends(expression: str, known: set[str]) -> str:
    """Turns a vk.xml depends expression into a Depends constant.

    `+` (all of) and `,` (any of) have equal precedence, so `a+b,c` would mean
    `(a+b),c`. An expression that mixes them without parentheses is refused:
    the only one so far meant something else. Depth is bounded by the
    parentheses in one attribute.
    """
    tokens = tokenize(expression)
    rust, position = parse_group(tokens, 0, known, expression)
    if position != len(tokens):
        sys.exit(f"unbalanced parentheses in {expression!r}")
    return rust


def combine(operator: str | None, operands: list[str]) -> str:
    if operator is None:
        return operands[0]
    variant = "All" if operator == "+" else "Any"
    return f"Depends::{variant}(&[{', '.join(operands)}])"


def parse_group(tokens, position, known, expression):
    """Parses up to the closing parenthesis, which ends a run of one operator."""
    operator, operands = None, []
    while position < len(tokens):
        token = tokens[position]
        if token == "(":
            operand, position = parse_group(tokens, position + 1, known, expression)
            if position >= len(tokens) or tokens[position] != ")":
                sys.exit(f"unbalanced parentheses in {expression!r}")
            operands.append(operand)
        elif token == ")":
            break
        elif token in "+,":
            if operator is not None and token != operator:
                sys.exit(f"{expression!r} mixes + and , without parentheses")
            operator = token
        else:
            operands.append(reference(token, known))
        position += 1
    return combine(operator, operands), position


def replacement(value: str | None, known: set[str]) -> str | None:
    if value is None:
        return None
    if value == "":
        return "Replacement::Nothing"
    if value.startswith("VK_VERSION_"):
        return f"Replacement::Core({version_constant(value)})"
    if value not in known:
        return f'Replacement::Unsupported(c"{value}")'
    return f"Replacement::Extension({ash_module(value)}::NAME)"


def extension_entry(extension: Extension, known: set[str]) -> str:
    module = ash_module(extension.name)
    entry = f"ExtensionInfo::{extension.kind}({module}::NAME, {module}::SPEC_VERSION)"
    if extension.depends:
        entry += f".depends({parse_depends(extension.depends, known)})"
    for method, value in (
        ("promoted_to", extension.promoted_to),
        ("deprecated_by", extension.deprecated_by),
        ("obsoleted_by", extension.obsoleted_by),
    ):
        rust = replacement(value, known)
        if rust is not None:
            entry += f".{method}({rust})"
    if extension.platform:
        entry += f".platform(Platform::{PLATFORMS[extension.platform]})"
    if extension.provisional:
        entry += ".provisional()"
    return entry + ","


def header(source: str) -> str:
    return (
        f"// @generated by tools/generate_tables.py from {source}\n"
        f"// Vulkan-Headers {HEADERS_TAG}, vk.xml SHA-256 {VK_XML_SHA256}.\n"
        "// Do not edit by hand; rerun the generator.\n\n"
    )


def used_names(body: str, names: list[str]) -> list[str]:
    return [name for name in names if re.search(rf"\b{name}(::|\(| \{{)", body)]


def table_file(source: str, module: str, item: str, entries: list[str]) -> str:
    """One part of a table: imports for what the entries use, then the const."""
    body = "\n".join(entries)
    imports = "use ash::vk;\n\n" if re.search(r"\bvk::", body) else ""
    names = used_names(body, [item, "Depends", "Platform", "Provider", "Replacement"])
    imports += f"use crate::capabilities::{module}::{{{', '.join(names)}}};\n\n"
    return (
        header(source)
        + imports
        + f"pub(super) const TABLE: &[{item}] = &[\n"
        + body
        + "\n];\n"
    )


def extension_file(entries: list[str]) -> str:
    return table_file("vk.xml <extension> elements", "extension_info", "ExtensionInfo", entries)


def feature_entry(struct: FeatureStruct) -> str:
    rust_type = "vk::" + struct.c_name.removeprefix("Vk") + "<'static>"
    members = ", ".join(f'"{member}"' for member in struct.members)
    providers = ", ".join(struct.providers)
    return (
        f'FeatureStructInfo::new::<{rust_type}>("{struct.c_name}", '
        f"&[{members}], &[{providers}]),"
    )


def feature_file(entries: list[str]) -> str:
    return table_file(
        "vk.xml structs that extend VkPhysicalDeviceFeatures2",
        "feature_info",
        "FeatureStructInfo",
        entries,
    )


def format_constant(name: str) -> str:
    # The registry writes ASTC block sizes as 4x4, ash as 4X4.
    return "vk::Format::" + name.removeprefix("VK_FORMAT_").upper()


def format_entry(found: Format) -> str:
    entry = (
        f"FormatInfo::new({format_constant(found.name)}, "
        f'"{found.compatibility_class}", {found.block_size})'
    )
    if found.block_extent != [1, 1, 1]:
        entry += f".blocks_of({found.block_extent})"
    if found.numeric_formats == {"SINT"}:
        entry += ".signed_integers()"
    if found.numeric_formats == {"UINT"}:
        entry += ".unsigned_integers()"
    if found.planes:
        planes = ", ".join(format_constant(plane) for plane in found.planes)
        entry += f".planes(&[{planes}])"
    return entry + ","


def format_file(entries: list[str]) -> str:
    return table_file("vk.xml <format> elements", "format_info", "FormatInfo", entries)


def command_entry(found: CommandSet) -> str:
    commands = ", ".join(f'"{command}"' for command in found.commands)
    return f"CommandSet {{ provider: {found.provider}, commands: &[{commands}] }},"


def command_file(entries: list[str]) -> str:
    return table_file(
        "vk.xml commands each version and extension requires",
        "command_set",
        "CommandSet",
        entries,
    )


def mod_file(
    extension_modules: list[str],
    feature_modules: list[str],
    format_modules: list[str],
    command_modules: list[str],
    core_members: list[str],
) -> str:
    modules = sorted(
        extension_modules + feature_modules + format_modules + command_modules
    )
    declarations = "".join(
        ("#[cfg(test)]\n" if module in command_modules else "") + f"mod {module};\n"
        for module in modules
    )
    commands = ", ".join(f"{module}::TABLE" for module in command_modules)
    extensions = ", ".join(f"{module}::TABLE" for module in extension_modules)
    features = ", ".join(f"{module}::TABLE" for module in feature_modules)
    formats = ", ".join(f"{module}::TABLE" for module in format_modules)
    members = ", ".join(f'"{member}"' for member in core_members)
    return (
        header("vk.xml")
        + "//! Extension, feature-struct and format tables generated from the Vulkan\n"
        + "//! registry.\n\n"
        + declarations
        + "\nuse core::mem::size_of;\n\n"
        + "use ash::vk;\n\n"
        + "#[cfg(test)]\nuse crate::capabilities::command_set::CommandSet;\n"
        + "use crate::capabilities::extension_info::ExtensionInfo;\n"
        + "use crate::capabilities::feature_info::FeatureStructInfo;\n"
        + "use crate::capabilities::format_info::FormatInfo;\n\n"
        + "/// Every Vulkan extension ash 0.38 knows, in parts by vendor.\n"
        + f"pub static EXTENSION_TABLES: &[&[ExtensionInfo]] = &[{extensions}];\n\n"
        + "/// Every struct ash 0.38 can chain into `VkPhysicalDeviceFeatures2`, in parts.\n"
        + f"pub static FEATURE_STRUCT_TABLES: &[&[FeatureStructInfo]] = &[{features}];\n\n"
        + "/// Every format ash 0.38 knows, in parts.\n"
        + f"pub(crate) static FORMAT_TABLES: &[&[FormatInfo]] = &[{formats}];\n\n"
        + "/// Every core and extension command ash 0.38 knows, in parts.\n"
        + "#[cfg(test)]\n"
        + f"pub(crate) static COMMAND_TABLES: &[&[CommandSet]] = &[{commands}];\n\n"
        + "/// The `VkBool32` members of `VkPhysicalDeviceFeatures`, in order.\n"
        + f"pub const CORE_FEATURE_MEMBERS: &[&str] = &[{members}];\n\n"
        + "const _: () = assert!(\n"
        + "    size_of::<vk::PhysicalDeviceFeatures>()\n"
        + "        == CORE_FEATURE_MEMBERS.len() * size_of::<vk::Bool32>()\n"
        + ");\n"
    )


def rustfmt(source: str) -> str:
    result = subprocess.run(
        ["rustfmt", "--edition", "2024", "--config-path", str(RUSTFMT_CONFIG), "--emit", "stdout"],
        input=source,
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        sys.exit(f"rustfmt failed:\n{result.stderr}")
    return result.stdout


def vendor_of(extension: Extension) -> str:
    return extension.name.split("_", 2)[1].lower()


def split_table(base: str, entries: list[str], render) -> dict[str, str]:
    """One file per table, split into numbered parts while any part is too long."""
    for parts in range(1, len(entries) + 1):
        size = -(-len(entries) // parts)
        chunks = [entries[start : start + size] for start in range(0, len(entries), size)]
        files = [rustfmt(render(chunk)) for chunk in chunks]
        if all(text.count("\n") <= MAX_FILE_LINES for text in files):
            if len(files) == 1:
                return {base: files[0]}
            return {f"{base}_{index + 1}": text for index, text in enumerate(files)}
    sys.exit(f"a single {base} entry is longer than {MAX_FILE_LINES} lines")


def generate(root: ET.Element) -> dict[str, str]:
    extensions = read_extensions(root)
    known = {extension.name for extension in extensions}
    by_vendor: dict[str, list[str]] = {}
    for extension in sorted(extensions, key=lambda extension: extension.name):
        by_vendor.setdefault(vendor_of(extension), []).append(extension_entry(extension, known))
    files = {}
    for vendor, entries in sorted(by_vendor.items()):
        files.update(split_table(vendor, entries, extension_file))
    extension_modules = sorted(files)
    structs = read_feature_structs(root)
    feature_files = split_table("features", [feature_entry(s) for s in structs], feature_file)
    files.update(feature_files)
    formats = read_formats(root)
    format_files = split_table("formats", [format_entry(f) for f in formats], format_file)
    files.update(format_files)
    sets = read_command_sets(root)
    command_files = split_table("commands", [command_entry(s) for s in sets], command_file)
    files.update(command_files)
    files["mod"] = rustfmt(
        mod_file(
            extension_modules,
            sorted(feature_files),
            sorted(format_files),
            sorted(command_files),
            core_feature_members(root),
        )
    )
    print(
        f"{len(extensions)} extensions, {len(structs)} feature structs, "
        f"{len(formats)} formats, {len(sets)} command sets",
        file=sys.stderr,
    )
    return {f"{name}.rs": text for name, text in files.items()}


def check(files: dict[str, str]) -> int:
    existing = {path.name for path in OUTPUT_DIR.glob("*.rs")}
    stale = sorted(existing - files.keys())
    differing = sorted(
        name
        for name, text in files.items()
        if not (OUTPUT_DIR / name).is_file() or (OUTPUT_DIR / name).read_text() != text
    )
    for name in stale + differing:
        print(f"out of date: {OUTPUT_DIR / name}", file=sys.stderr)
    return 1 if stale or differing else 0


def write(files: dict[str, str]) -> None:
    OUTPUT_DIR.mkdir(parents=True, exist_ok=True)
    for path in OUTPUT_DIR.glob("*.rs"):
        if path.name not in files:
            path.unlink()
    for name, text in files.items():
        (OUTPUT_DIR / name).write_text(text)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--vk-xml", type=Path, help="use this vk.xml instead of downloading")
    parser.add_argument("--check", action="store_true", help="compare instead of writing")
    args = parser.parse_args()
    data = fetch_vk_xml(args.vk_xml)
    # Parsed only after the SHA-256 check, so the stdlib parser only ever sees the
    # known registry file, which has no entity definitions.
    files = generate(ET.fromstring(data))
    if args.check:
        return check(files)
    write(files)
    return 0


if __name__ == "__main__":
    sys.exit(main())
