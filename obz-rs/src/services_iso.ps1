param(
    [Parameter(Mandatory=$true)][string]$Source,
    [Parameter(Mandatory=$true,ParameterSetName='File')][string]$Output,
    [Parameter(Mandatory=$true,ParameterSetName='Stream')][switch]$StreamImage
)
$ErrorActionPreference = 'Stop'
# Fixed helper; caller values are arguments, never interpolated into source.
$null = Add-Type -TypeDefinition @'
using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Security.Cryptography;
public static class OpenBandiZipIsoStream {
    public static void Save(object value, string path, long expected) {
        IStream stream = (IStream)value;
        IntPtr read = Marshal.AllocHGlobal(4);
        try {
            using (Stream output = expected > 0 ? Console.OpenStandardOutput()
                    : new FileStream(path, FileMode.Create, FileAccess.Write, FileShare.None))
            using (var digest = expected > 0 ? SHA256.Create() : null) {
                byte[] buffer = new byte[1024 * 1024];
                long total = 0;
                while (true) {
                    Marshal.WriteInt32(read, 0);
                    stream.Read(buffer, buffer.Length, read);
                    int count = Marshal.ReadInt32(read);
                    if (count == 0) break;
                    output.Write(buffer, 0, count);
                    if (digest != null) {
                        digest.TransformBlock(buffer, 0, count, buffer, 0);
                        total = checked(total + count);
                    }
                }
                if (expected == 0) {
                    ((FileStream)output).Flush(true);
                    return;
                }
                output.Flush();
                if (total != expected) throw new IOException("Incomplete IMAPI image");
                digest.TransformFinalBlock(new byte[0], 0, 0);
                // stdout contains image bytes only. The parent accepts one
                // fixed-size binary receipt on the separate error channel.
                using (var receipt = Console.OpenStandardError()) {
                    receipt.Write(System.Text.Encoding.ASCII.GetBytes("QZISO1OK"), 0, 8);
                    receipt.Write(BitConverter.GetBytes(total), 0, 8);
                    receipt.Write(digest.Hash, 0, 32);
                    receipt.Flush();
                }
            }
        } finally { Marshal.FreeHGlobal(read); }
    }
}
'@
$image = New-Object -ComObject IMAPI2FS.MsftFileSystemImage
try {
    [void]$image.ChooseImageDefaultsForMediaType(12)
    $image.FileSystemsToCreate = 3 # ISO9660 + Joliet
    $image.FreeMediaBlocks = 2147483647
    $image.VolumeName = 'OpenBandiZip'
    [void]$image.Root.AddTree($Source, $false)
    $result = $image.CreateResultImage()
    $expected = [long]0
    if ($StreamImage) {
        $expected = [long]$result.TotalBlocks * [long]$result.BlockSize
        if ($expected -le 0) { throw 'Invalid IMAPI image length' }
    }
    [OpenBandiZipIsoStream]::Save($result.ImageStream, $Output, $expected)
} finally {
    if ($null -ne $image) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($image) }
}
