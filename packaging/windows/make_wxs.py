#!/usr/bin/env python3
"""Generate a WiX v3 source file for the HeadMorph MSI from a staging directory."""

import argparse
import pathlib
import uuid
from xml.sax.saxutils import escape

UPGRADE_NAMESPACE = uuid.UUID("5f9b6f0e-6d0d-4b8e-a2fc-5f0b6a0d8e21")


def guid(name: str) -> str:
    return "{" + str(uuid.uuid5(UPGRADE_NAMESPACE, name)).upper() + "}"


def render(stage: pathlib.Path) -> tuple[str, list[str], int]:
    files = sorted(path for path in stage.rglob("*") if path.is_file())
    if not files:
        raise SystemExit(f"no files in staging directory {stage}")
    if not any(path.relative_to(stage).as_posix().lower() == "headmorph.exe" for path in files):
        raise SystemExit("headmorph.exe is missing from the MSI staging directory")

    components: list[str] = []
    component_ids: list[str] = []
    files_by_dir: dict[pathlib.Path, list[pathlib.Path]] = {}
    dirs_by_parent: dict[pathlib.Path, list[pathlib.Path]] = {}
    all_dirs: set[pathlib.Path] = set()
    for path in files:
        parent = path.relative_to(stage).parent
        files_by_dir.setdefault(parent, []).append(path)
        current = pathlib.Path()
        while current != parent:
            next_part = parent.parts[len(current.parts)]
            current = current / next_part
            if current not in all_dirs:
                all_dirs.add(current)
                dirs_by_parent.setdefault(current.parent, []).append(current)

    for index, path in enumerate(files):
        component_id = f"FileComponent{index}"
        file_id = f"File{index}"
        relative = path.relative_to(stage).as_posix()
        components.append(
            f'<Component Id="{component_id}" Guid="{guid("file-" + relative)}" Win64="yes">'
            f'<File Id="{file_id}" Name="{escape(path.name)}" Source="{escape(path.as_posix())}" KeyPath="yes" />'
            f"</Component>"
        )
        component_ids.append(component_id)

    directory_ids: dict[pathlib.Path, str] = {}
    for index, directory in enumerate(sorted(all_dirs, key=lambda p: p.parts)):
        directory_ids[directory] = f"DataDir{index}"

    def render_dir(parent: pathlib.Path, indent: str) -> list[str]:
        lines: list[str] = []
        for path in files_by_dir.get(parent, []):
            index = files.index(path)
            lines.append(indent + components[index])
        for directory in sorted(dirs_by_parent.get(parent, []), key=lambda p: p.name):
            directory_id = directory_ids[directory]
            lines.append(
                f'{indent}<Directory Id="{directory_id}" Name="{escape(directory.name)}">'
            )
            lines.extend(render_dir(directory, indent + "  "))
            lines.append(indent + "</Directory>")
        return lines

    root_xml = "\n".join(render_dir(pathlib.Path(), "          "))
    refs = "\n".join(f'      <ComponentRef Id="{component_id}" />' for component_id in component_ids)
    return root_xml, [refs], len(files)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--version", required=True)
    parser.add_argument("--stage", required=True, type=pathlib.Path)
    parser.add_argument("--out", required=True, type=pathlib.Path)
    args = parser.parse_args()

    stage = args.stage.resolve()
    root_xml, refs, file_count = render(stage)
    product_id = guid(f"product-{args.version}")
    upgrade_code = guid("upgrade-code")
    shortcut_guid = guid("component-headmorph-shortcut")
    refs_xml = refs[0]

    xml = f'''<?xml version="1.0" encoding="UTF-8"?>
<Wix xmlns="http://schemas.microsoft.com/wix/2006/wi">
  <Product Id="{product_id}" Name="HeadMorph" Language="1033" Version="{args.version}" Manufacturer="Andrey Velikoredchanin" UpgradeCode="{upgrade_code}">
    <Package InstallerVersion="500" Compressed="yes" InstallScope="perMachine" />
    <Media Id="1" Cabinet="headmorph.cab" EmbedCab="yes" />
    <MajorUpgrade DowngradeErrorMessage="A newer version of HeadMorph is already installed." />
    <Directory Id="TARGETDIR" Name="SourceDir">
      <Directory Id="ProgramFiles64Folder">
        <Directory Id="INSTALLDIR" Name="HeadMorph">
{root_xml}
        </Directory>
      </Directory>
      <Directory Id="ProgramMenuFolder">
        <Directory Id="ApplicationProgramsFolder" Name="HeadMorph">
          <Component Id="StartMenuShortcut" Guid="{shortcut_guid}" Win64="yes">
            <Shortcut Id="ApplicationStartMenuShortcut" Name="HeadMorph" Directory="ApplicationProgramsFolder" Target="[INSTALLDIR]headmorph.exe" WorkingDirectory="INSTALLDIR" />
            <RemoveFolder Id="RemoveApplicationProgramsFolder" On="uninstall" />
            <RegistryValue Root="HKCU" Key="Software\\HeadMorph" Name="installed" Type="integer" Value="1" KeyPath="yes" />
          </Component>
        </Directory>
      </Directory>
    </Directory>
    <Feature Id="MainFeature" Title="HeadMorph" Level="1">
{refs_xml}
      <ComponentRef Id="StartMenuShortcut" />
    </Feature>
  </Product>
</Wix>
'''
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(xml, encoding='utf-8')
    print(f"generated {args.out} with {file_count} files")


if __name__ == "__main__":
    main()
