#!/usr/bin/env python3
"""Generate a WiX v3 source file for the HeadMorph MSI from a staging directory."""

import argparse
import pathlib
import uuid
from xml.sax.saxutils import escape

UPGRADE_NAMESPACE = uuid.UUID("5f9b6f0e-6d0d-4b8e-a2fc-5f0b6a0d8e21")


def guid(name: str) -> str:
    return "{" + str(uuid.uuid5(UPGRADE_NAMESPACE, name)).upper() + "}"


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--version", required=True)
    parser.add_argument("--stage", required=True, type=pathlib.Path)
    parser.add_argument("--out", required=True, type=pathlib.Path)
    args = parser.parse_args()

    stage = args.stage.resolve()
    files = sorted(path for path in stage.iterdir() if path.is_file())
    if not files:
        raise SystemExit(f"no files in staging directory {stage}")
    exe = next((path for path in files if path.name.lower() == "headmorph.exe"), None)
    if exe is None:
        raise SystemExit("headmorph.exe is missing from the MSI staging directory")

    product_id = guid(f"product-{args.version}")
    upgrade_code = guid("upgrade-code")
    main_guid = guid("component-headmorph-exe")
    runtime_guid = guid("component-headmorph-runtime")
    shortcut_guid = guid("component-headmorph-shortcut")

    runtime_files = []
    for index, path in enumerate(files):
        if path == exe:
            continue
        source = escape(path.as_posix())
        runtime_files.append(
            f'          <File Id="RuntimeFile{index}" Name="{escape(path.name)}" Source="{source}" />'
        )
    runtime_xml = "\n".join(runtime_files)

    xml = f'''<?xml version="1.0" encoding="UTF-8"?>
<Wix xmlns="http://schemas.microsoft.com/wix/2006/wi">
  <Product Id="{product_id}" Name="HeadMorph" Language="1033" Version="{args.version}" Manufacturer="Andrey Velikoredchanin" UpgradeCode="{upgrade_code}">
    <Package InstallerVersion="500" Compressed="yes" InstallScope="perMachine" />
    <Media Id="1" Cabinet="headmorph.cab" EmbedCab="yes" />
    <MajorUpgrade DowngradeErrorMessage="A newer version of HeadMorph is already installed." />
    <Directory Id="TARGETDIR" Name="SourceDir">
      <Directory Id="ProgramFiles64Folder">
        <Directory Id="INSTALLDIR" Name="HeadMorph">
          <Component Id="MainExe" Guid="{main_guid}" Win64="yes">
            <File Id="HeadMorphExe" Name="headmorph.exe" Source="{escape(exe.as_posix())}" KeyPath="yes" />
          </Component>
          <Component Id="RuntimeFiles" Guid="{runtime_guid}" Win64="yes">
{runtime_xml}
          </Component>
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
      <ComponentRef Id="MainExe" />
      <ComponentRef Id="RuntimeFiles" />
      <ComponentRef Id="StartMenuShortcut" />
    </Feature>
  </Product>
</Wix>
'''
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(xml, encoding='utf-8')
    print(f"generated {args.out} with {len(files)} files")


if __name__ == "__main__":
    main()
