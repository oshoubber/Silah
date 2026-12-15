#Requires -Version 7.0
# Build an offline Windows Installer package with the standard service tables.
# This script authors files only. It never installs or starts services.
param(
    [string]$Destination = (Join-Path $PSScriptRoot '../target/portable'),
    [string]$Service = (Join-Path $PSScriptRoot '../target/release/SilahCpuSensor.exe')
)
$ErrorActionPreference = 'Stop'
$driver = (Resolve-Path (Join-Path $PSScriptRoot '../third_party/PawnIO/PawnIO_setup.exe')).Path
$known = '1F519A22E47187F70A1379A48CA604981C4FCF694F4E65B734AAA74A9FBA3032'
if ((Get-FileHash $driver).Hash -ne $known -or (Get-AuthenticodeSignature $driver).Status -ne 'Valid') {
    throw 'Bundled PawnIO driver failed verification.'
}
$serviceFile = Get-Item -LiteralPath $Service
$version = $serviceFile.VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') {throw "Missing service version in $Service"}
$destination = (New-Item -ItemType Directory -Path $Destination -Force).FullName
$name = 'SilahCpuSensorSetup.msi'
$work = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP ('Silah MSI '+[guid]::NewGuid().ToString('N')))).FullName
$path = Join-Path $work $name
$cab = Join-Path $work 'sensor.cab'
& "$env:SystemRoot\System32\makecab.exe" /D CompressionType=MSZIP $serviceFile.FullName $cab | Out-Null
if ($LASTEXITCODE -or !(Test-Path -LiteralPath $cab)) {throw 'Could not create CPU sensor cabinet.'}

# PowerShell 7 needs explicit IDispatch access for the Installer automation API.
function Invoke-InstallerMember($Object,[string]$Member,[object[]]$Arguments=@(),[string]$Mode='InvokeMethod') {
    for ($k=0; $k -lt $Arguments.Count; $k++) { if ($null -ne $Arguments[$k]) {$Arguments[$k]=$Arguments[$k].PSObject.BaseObject} }
    $Object.GetType().InvokeMember($Member,[Reflection.BindingFlags]$Mode,$null,$Object,$Arguments)
}
$installer = New-Object -ComObject WindowsInstaller.Installer
$db = Invoke-InstallerMember $installer 'OpenDatabase' @($path,3)
function Invoke-InstallerSql([string]$Sql,$Record=$null) {
    try {
        $view = Invoke-InstallerMember $db 'OpenView' @($Sql)
        if ($null -eq $Record) { Invoke-InstallerMember $view 'Execute' }
        else {Invoke-InstallerMember $view 'Execute' @($Record)}
        Invoke-InstallerMember $view 'Close'
    } catch {throw "$Sql -- $($_.Exception.Message)"}
}
$columns=@{}
function New-InstallerTable([string]$Table,[string]$Fields,[string]$Key) {
    $columns[$Table]=@()
    $definition=foreach ($part in $Fields.Split(',')) {
        $col,$type=$part.Trim().Split(' ',2)
        $columns[$Table]+=$col
        ('{0}{1}{0} {2}' -f [char]96,$col,$type)
    }
    $keys=($Key.Split(',')|ForEach-Object {'{0}{1}{0}' -f [char]96,$_}) -join ','
    Invoke-InstallerSql ('CREATE TABLE {0}{1}{0} ({2} PRIMARY KEY {3})' -f [char]96,$Table,($definition -join ','),$keys)
}
function Add-InstallerRow([string]$Table,[object[]]$Values) {
    $list=$columns[$Table]
    if ($Values.Count -ne $list.Count){throw "$Table expects $($list.Count) fields, got $($Values.Count)"}
    $record=Invoke-InstallerMember $installer 'CreateRecord' @([int]$Values.Count)
    $names=($list|ForEach-Object {'{0}{1}{0}' -f [char]96,$_}) -join ','
    $slots=(@('?')*$list.Count) -join ','
    for ($i=0;$i -lt $Values.Count;$i++) {
        $v=$Values[$i]
        if ($null -eq $v){continue}
        if ($v -is [IO.FileInfo]) { Invoke-InstallerMember $record 'SetStream' @(($i+1),$v.FullName) }
        elseif ($v -is [int]) { Invoke-InstallerMember $record 'IntegerData' @(($i+1),$v) 'SetProperty' }
        else { Invoke-InstallerMember $record 'StringData' @(($i+1),[string]$v) 'SetProperty' }
    }
    Invoke-InstallerSql ('INSERT INTO {0}{1}{0} ({2}) VALUES ({3})' -f [char]96,$Table,$names,$slots) $record
}
$summary=Invoke-InstallerMember $db 'SummaryInformation' @(15) 'GetProperty'
$props=@{2='Installation Database';3='Silah CPU Sensor';4='Silah';7='x64;1033';9=[guid]::NewGuid().ToString('B').ToUpperInvariant();14=500;15=2;18='Silah';19=2}
foreach($id in $props.Keys){Invoke-InstallerMember $summary 'Property' @($id,$props[$id]) 'SetProperty'}
Invoke-InstallerMember $summary 'Persist'

New-InstallerTable Property 'Property CHAR(72) NOT NULL,Value CHAR(0) NOT NULL LOCALIZABLE' Property
$properties=[ordered]@{
    ProductName='Silah CPU Sensor';Manufacturer='Silah';ProductLanguage='1033';ProductVersion=$version
    ProductCode='{E1F7F722-D3D7-43EC-A16C-07423E5E6E44}';UpgradeCode='{027421E7-D14B-4795-92D7-DCA367A72164}'
    ALLUSERS='1';ARPNOMODIFY='1';INSTALLLEVEL='1';DefaultUIFont='Normal';SecureCustomProperties='PAWNIOPRESENT'
}
foreach($entry in $properties.GetEnumerator()){Add-InstallerRow Property @($entry.Key,$entry.Value)}
New-InstallerTable Directory 'Directory CHAR(72) NOT NULL,Directory_Parent CHAR(72),DefaultDir CHAR(255) NOT NULL LOCALIZABLE' Directory
Add-InstallerRow Directory @('TARGETDIR',$null,'SourceDir')
Add-InstallerRow Directory @('ProgramFiles64Folder','TARGETDIR','.')
Add-InstallerRow Directory @('SilahSensorFolder','ProgramFiles64Folder','SILAHCPU|Silah CPU Sensor')
New-InstallerTable Component 'Component CHAR(72) NOT NULL,ComponentId CHAR(38),Directory_ CHAR(72) NOT NULL,Attributes SHORT NOT NULL,Condition CHAR(255),KeyPath CHAR(72)' Component
Add-InstallerRow Component @('Sensor','{249C2076-3B51-4FF4-B26D-F538633DA7B2}','SilahSensorFolder',256,$null,'SilahCpuSensor.exe')
New-InstallerTable Registry 'Registry CHAR(72) NOT NULL,Root SHORT NOT NULL,Key CHAR(255) NOT NULL LOCALIZABLE,Name CHAR(255) LOCALIZABLE,Value CHAR(0) LOCALIZABLE,Component_ CHAR(72) NOT NULL' Registry
Add-InstallerRow Registry @('ControllerOwner',2,'SOFTWARE\Silah\Sensor','ControllerSid','[UserSID]','Sensor')
New-InstallerTable Feature 'Feature CHAR(38) NOT NULL,Feature_Parent CHAR(38),Title CHAR(64) LOCALIZABLE,Description CHAR(255) LOCALIZABLE,Display SHORT,Level SHORT NOT NULL,Directory_ CHAR(72),Attributes SHORT NOT NULL' Feature
Add-InstallerRow Feature @('CpuSensor',$null,'Silah CPU Sensor','Reads CPU temperature and motherboard fan speeds for Silah.',1,1,$null,0)
New-InstallerTable FeatureComponents 'Feature_ CHAR(38) NOT NULL,Component_ CHAR(72) NOT NULL' 'Feature_,Component_'
Add-InstallerRow FeatureComponents @('CpuSensor','Sensor')
New-InstallerTable File 'File CHAR(72) NOT NULL,Component_ CHAR(72) NOT NULL,FileName CHAR(255) NOT NULL LOCALIZABLE,FileSize LONG NOT NULL,Version CHAR(72),Language CHAR(20),Attributes SHORT,Sequence SHORT NOT NULL' File
Add-InstallerRow File @('SilahCpuSensor.exe','Sensor','SILAHSEN.EXE|SilahCpuSensor.exe',[int]$serviceFile.Length,$version,'1033',512,1)
New-InstallerTable Media 'DiskId SHORT NOT NULL,LastSequence SHORT NOT NULL,DiskPrompt CHAR(64) LOCALIZABLE,Cabinet CHAR(255),VolumeLabel CHAR(32),Source CHAR(72)' DiskId
Add-InstallerRow Media @(1,1,$null,'#sensor.cab',$null,$null)
$columns['_Streams']=@('Name','Data')
Add-InstallerRow _Streams @('sensor.cab',(Get-Item $cab))

New-InstallerTable ServiceInstall 'ServiceInstall CHAR(72) NOT NULL,Name CHAR(255) NOT NULL,DisplayName CHAR(255) LOCALIZABLE,ServiceType LONG NOT NULL,StartType LONG NOT NULL,ErrorControl LONG NOT NULL,LoadOrderGroup CHAR(255),Dependencies CHAR(255),StartName CHAR(255),Password CHAR(255),Arguments CHAR(255),Component_ CHAR(72) NOT NULL,Description CHAR(255) LOCALIZABLE' ServiceInstall
Add-InstallerRow ServiceInstall @('Sensor','SilahCpuSensor','Silah CPU Sensor',16,2,32769,$null,$null,$null,$null,$null,'Sensor','Reads CPU temperature and supported fan speeds on demand. Supports optional speed control on two X870E AORUS MASTER system fan headers.')
New-InstallerTable ServiceControl 'ServiceControl CHAR(72) NOT NULL,Name CHAR(255) NOT NULL,Event SHORT NOT NULL,Arguments CHAR(255),Wait SHORT,Component_ CHAR(72) NOT NULL' ServiceControl
Add-InstallerRow ServiceControl @('Sensor','SilahCpuSensor',163,$null,1,'Sensor')
# AppSearch always queries Signature, even for a raw registry value.
# Leave this table empty so Windows looks for the value and not a file.
New-InstallerTable Signature 'Signature CHAR(72) NOT NULL,FileName CHAR(255) NOT NULL,MinVersion CHAR(20),MaxVersion CHAR(20),MinSize LONG,MaxSize LONG,MinDate LONG,MaxDate LONG,Languages CHAR(255)' Signature
New-InstallerTable RegLocator 'Signature_ CHAR(72) NOT NULL,Root SHORT NOT NULL,Key CHAR(255) NOT NULL,Name CHAR(255),Type SHORT' Signature_
Add-InstallerRow RegLocator @('PawnDriver',2,'SYSTEM\CurrentControlSet\Services\PawnIO','ImagePath',18)
New-InstallerTable AppSearch 'Property CHAR(72) NOT NULL,Signature_ CHAR(72) NOT NULL' 'Property,Signature_'
Add-InstallerRow AppSearch @('PAWNIOPRESENT','PawnDriver')
New-InstallerTable LaunchCondition 'Condition CHAR(255) NOT NULL,Description CHAR(255) NOT NULL LOCALIZABLE' Condition
Add-InstallerRow LaunchCondition @('Installed OR VersionNT64','Silah CPU Sensor requires 64-bit Windows.')
New-InstallerTable Binary 'Name CHAR(72) NOT NULL,Data OBJECT NOT NULL' Name
Add-InstallerRow Binary @('SignedPawnInstaller',(Get-Item $driver))
New-InstallerTable CustomAction 'Action CHAR(72) NOT NULL,Type SHORT NOT NULL,Source CHAR(72),Target CHAR(255),ExtendedType LONG' Action
Add-InstallerRow CustomAction @('InstallPawnIO',3074,'SignedPawnInstaller','-install -silent',$null)

New-InstallerTable TextStyle 'TextStyle CHAR(72) NOT NULL,FaceName CHAR(32) NOT NULL,Size SHORT NOT NULL,Color LONG,StyleBits SHORT' TextStyle
Add-InstallerRow TextStyle @('Normal','Segoe UI',9,$null,0)
Add-InstallerRow TextStyle @('Title','Segoe UI',13,$null,1)
New-InstallerTable Dialog 'Dialog CHAR(72) NOT NULL,HCentering SHORT NOT NULL,VCentering SHORT NOT NULL,Width SHORT NOT NULL,Height SHORT NOT NULL,Attributes LONG,Title CHAR(128) LOCALIZABLE,Control_First CHAR(50) NOT NULL,Control_Default CHAR(50),Control_Cancel CHAR(50)' Dialog
Add-InstallerRow Dialog @('Setup',50,50,332,191,3,'Silah CPU Sensor Setup','Cancel','Cancel','Cancel')
New-InstallerTable Control 'Dialog_ CHAR(72) NOT NULL,Control CHAR(50) NOT NULL,Type CHAR(20) NOT NULL,X SHORT NOT NULL,Y SHORT NOT NULL,Width SHORT NOT NULL,Height SHORT NOT NULL,Attributes LONG,Property CHAR(50),Text CHAR(0) LOCALIZABLE,Control_Next CHAR(50),Help CHAR(50) LOCALIZABLE' 'Dialog_,Control'
Add-InstallerRow Control @('Setup','Heading','Text',19,16,298,24,3,$null,'{\Title}Enable hardware readings in Silah?',$null,$null)
Add-InstallerRow Control @('Setup','Body','Text',20,48,292,41,3,$null,'The service reads CPU temperature and fan RPM. Your Windows account can also control two system fan headers on the X870E AORUS MASTER.',$null,$null)
$driverInfo = 'If needed, setup also installs the signed PawnIO driver. Removing the service leaves this shared driver installed.'
Add-InstallerRow Control @('Setup','Driver','Text',20,94,292,45,3,$null,$driverInfo,$null,$null)
Add-InstallerRow Control @('Setup','Cancel','PushButton',161,149,69,24,3,$null,'Cancel','Install',$null)
Add-InstallerRow Control @('Setup','Install','PushButton',236,149,75,24,3,$null,'Install','Cancel',$null)
New-InstallerTable ControlEvent 'Dialog_ CHAR(72) NOT NULL,Control_ CHAR(50) NOT NULL,Event CHAR(50) NOT NULL,Argument CHAR(255) NOT NULL,Condition CHAR(255),Ordering SHORT' 'Dialog_,Control_,Event,Argument,Condition'
Add-InstallerRow ControlEvent @('Setup','Cancel','EndDialog','Exit','1',1)
Add-InstallerRow ControlEvent @('Setup','Install','EndDialog','Return','1',1)
foreach ($sequence in 'InstallExecuteSequence','InstallUISequence') {
    New-InstallerTable $sequence 'Action CHAR(72) NOT NULL,Condition CHAR(255),Sequence SHORT' Action
    $common=[ordered]@{AppSearch=400;LaunchConditions=500;CostInitialize=800;FileCost=900;CostFinalize=1000}
    foreach($entry in $common.GetEnumerator()){Add-InstallerRow $sequence @($entry.Key,$null,$entry.Value)}
}
Add-InstallerRow InstallUISequence @('Setup','NOT Installed',1200)
Add-InstallerRow InstallUISequence @('ExecuteAction',$null,1300)
$actions=[ordered]@{
    InstallValidate=1400;InstallInitialize=1500;ProcessComponents=1600;UnpublishFeatures=1800
    StopServices=1900;DeleteServices=2000;RemoveRegistryValues=2600;RemoveFiles=3500;InstallFiles=4000;WriteRegistryValues=5000
    InstallServices=5800;StartServices=5900;RegisterUser=6000;RegisterProduct=6100
    PublishFeatures=6300;PublishProduct=6400;InstallFinalize=6600
}
foreach($entry in $actions.GetEnumerator()){Add-InstallerRow InstallExecuteSequence @($entry.Key,$null,$entry.Value)}
Add-InstallerRow InstallExecuteSequence @('InstallPawnIO','NOT Installed AND NOT PAWNIOPRESENT AND NOT REMOVE',5700)
Invoke-InstallerMember $db 'Commit'
[void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($summary)
[void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($db)
[GC]::Collect()
[GC]::WaitForPendingFinalizers()
$target=Join-Path $destination $name
Copy-Item -LiteralPath $path -Destination $target -Force
Remove-Item -LiteralPath $cab,$path
Remove-Item -LiteralPath $work
Get-Item -LiteralPath $target | Select-Object Name,Length
