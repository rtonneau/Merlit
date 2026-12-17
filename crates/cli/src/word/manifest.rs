//! The manifest of the Word add-in: what Word reads to show the Merlit button and to find the pane. Desktop
//! Word loaded a manifest of this form from the user's own registration (ADR 0023).

use super::{Address, PAGE};

/// The add-in, for Word: never change it, or Word takes the pane for another add-in.
pub const ID: &str = "b3a0f6c4-2c1e-4d0b-8f57-6e1d9a4c7e25";

/// The manifest text for a service at this address.
pub fn text(address: &Address) -> String {
    let origin = address.origin();
    let sizes = [16, 32, 80];
    let icon: String = sizes.iter().map(|n| format!("<bt:Image size=\"{n}\" resid=\"Icon.{n}\"/>")).collect();
    let images: String = sizes
        .iter()
        .map(|n| format!("<bt:Image id=\"Icon.{n}\" DefaultValue=\"{origin}/word/icon-{n}.png\"/>"))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<OfficeApp xmlns="http://schemas.microsoft.com/office/appforoffice/1.1" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:bt="http://schemas.microsoft.com/office/officeappbasictypes/1.0" xsi:type="TaskPaneApp">
  <Id>{ID}</Id>
  <Version>1.0.0.0</Version>
  <ProviderName>Merlit</ProviderName>
  <DefaultLocale>en-US</DefaultLocale>
  <DisplayName DefaultValue="Merlit"/>
  <Description DefaultValue="Citations and bibliography from your Merlit library"/>
  <IconUrl DefaultValue="{origin}/word/icon-32.png"/>
  <HighResolutionIconUrl DefaultValue="{origin}/word/icon-64.png"/>
  <SupportUrl DefaultValue="https://github.com/rtonneau/Merlit"/>
  <Hosts><Host Name="Document"/></Hosts>
  <DefaultSettings><SourceLocation DefaultValue="{origin}/{PAGE}"/></DefaultSettings>
  <Permissions>ReadWriteDocument</Permissions>
  <VersionOverrides xmlns="http://schemas.microsoft.com/office/taskpaneappversionoverrides" xsi:type="VersionOverridesV1_0">
    <Hosts><Host xsi:type="Document"><DesktopFormFactor><ExtensionPoint xsi:type="PrimaryCommandSurface"><OfficeTab id="TabHome"><Group id="Merlit.Group">
      <Label resid="Merlit.Label"/>
      <Icon>{icon}</Icon>
      <Control xsi:type="Button" id="Merlit.Open">
        <Label resid="Merlit.Label"/>
        <Supertip><Title resid="Merlit.Label"/><Description resid="Merlit.Tip"/></Supertip>
        <Icon>{icon}</Icon>
        <Action xsi:type="ShowTaskpane"><TaskpaneId>Merlit.Pane</TaskpaneId><SourceLocation resid="Merlit.Url"/></Action>
      </Control>
    </Group></OfficeTab></ExtensionPoint></DesktopFormFactor></Host></Hosts>
    <Resources>
      <bt:Images>{images}</bt:Images>
      <bt:Urls><bt:Url id="Merlit.Url" DefaultValue="{origin}/{PAGE}"/></bt:Urls>
      <bt:ShortStrings><bt:String id="Merlit.Label" DefaultValue="Merlit"/></bt:ShortStrings>
      <bt:LongStrings><bt:String id="Merlit.Tip" DefaultValue="Insert citations and the bibliography from your Merlit library"/></bt:LongStrings>
    </Resources>
  </VersionOverrides>
</OfficeApp>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_address_of_the_manifest_is_the_one_of_the_service() {
        let address = Address { port: 4321, ..Address::default() };
        let text = text(&address);
        assert!(text.contains("DefaultValue=\"https://localhost:4321/word.html\""), "{text}");
        assert_eq!(
            text.matches("localhost").count(),
            text.matches(&format!("\"{}/", address.origin())).count(),
            "{text}"
        );
    }
}
