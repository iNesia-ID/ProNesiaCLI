function New-ProNesiaPluginXml {
    [OutputType([System.Xml.XmlDocument])]
    param(
        [Parameter(Mandatory = $true)][string]$Model,
        [Parameter(Mandatory = $true)][ValidatePattern('^[0-9a-fA-F]{16,128}$')][string]$Token
    )
    $readerSettings = New-Object System.Xml.XmlReaderSettings
    $readerSettings.DtdProcessing = [System.Xml.DtdProcessing]::Prohibit
    $readerSettings.XmlResolver = $null
    $readerSettings.MaxCharactersInDocument = 67108864
    $textReader = New-Object System.IO.StringReader($Model)
    $reader = [System.Xml.XmlReader]::Create($textReader, $readerSettings)
    $document = New-Object System.Xml.XmlDocument
    $document.PreserveWhitespace = $true
    $document.XmlResolver = $null
    try { $document.Load($reader) }
    finally { $reader.Dispose(); $textReader.Dispose() }
    $root = $document.DocumentElement
    if (-not $root -or $root.Name -ne 'roblox' -or $root.GetAttribute('version') -ne '4') {
        throw 'Format model plugin harus Roblox XML version 4.'
    }
    $roots = @($root.SelectNodes("./Item[@class='Script'][Properties/string[@name='Name']='ProNesiaCLI']"))
    if ($roots.Count -ne 1) { throw 'Model harus memiliki tepat satu Script utama ProNesiaCLI.' }
    $main = $roots[0]
    $configs = @($main.SelectNodes("./Item[@class='ModuleScript'][Properties/string[@name='Name']='Config']"))
    if ($configs.Count -gt 1) { throw 'Model memiliki lebih dari satu Config pada Script utama.' }
    if ($configs.Count -eq 1) {
        $config = $configs[0]
        $properties = $config.SelectSingleNode('./Properties')
    } else {
        $config = $document.CreateElement('Item')
        [void]$config.SetAttribute('class', 'ModuleScript')
        $reference = 'ProNesiaConnectionConfig'
        $suffix = 1
        while ($document.SelectSingleNode("//*[@referent='$reference']")) {
            $reference = 'ProNesiaConnectionConfig_' + $suffix; $suffix++
        }
        [void]$config.SetAttribute('referent', $reference)
        $properties = $document.CreateElement('Properties')
        [void]$config.AppendChild($properties)
        $name = $document.CreateElement('string')
        [void]$name.SetAttribute('name', 'Name'); $name.InnerText = 'Config'
        [void]$properties.AppendChild($name)
        [void]$main.AppendChild($config)
    }
    $sources = @($properties.SelectNodes("./ProtectedString[@name='Source']"))
    if ($sources.Count -gt 1) { throw 'Config memiliki Source ganda.' }
    if ($sources.Count -eq 1) { $source = $sources[0] }
    else {
        $source = $document.CreateElement('ProtectedString')
        [void]$source.SetAttribute('name', 'Source'); [void]$properties.AppendChild($source)
    }
    $source.InnerText = 'return { token = "' + $Token + '" }'
    return ,$document
}

function Write-ProNesiaPluginXml {
    param(
        [Parameter(Mandatory = $true)][System.Xml.XmlDocument]$Document,
        [Parameter(Mandatory = $true)][string]$Path
    )
    $fullPath = [System.IO.Path]::GetFullPath($Path)
    $temporary = $fullPath + '.tmp-' + [Guid]::NewGuid().ToString('N')
    $settings = New-Object System.Xml.XmlWriterSettings
    $settings.Encoding = New-Object System.Text.UTF8Encoding($false)
    $settings.Indent = $false
    $settings.NewLineHandling = [System.Xml.NewLineHandling]::Entitize
    try {
        $writer = [System.Xml.XmlWriter]::Create($temporary, $settings)
        try { $Document.Save($writer) } finally { $writer.Dispose() }
        if ([System.IO.File]::Exists($fullPath)) { [System.IO.File]::Replace($temporary, $fullPath, [NullString]::Value) }
        else { [System.IO.File]::Move($temporary, $fullPath) }
    } finally {
        if ([System.IO.File]::Exists($temporary)) { [System.IO.File]::Delete($temporary) }
    }
}
