' Start-Hidden.vbs
' Starts the ProNesiaCLI bridge supervisor without a window. Windows runs it at login (HKCU Run), and
' "pronesia start" and the Start menu shortcut use it too.
' Node.js is looked up every time it runs, so a Node.js that moved or was updated after installing does not
' keep the bridge from starting after a reboot. Each run is logged in .pronesia\autostart.log.
' Keep this file ASCII: Windows Script Host reads it in the system code page.
Option Explicit

Dim fso, shell, root, data, supervisor, logPath, node
Set fso = CreateObject("Scripting.FileSystemObject")
Set shell = CreateObject("WScript.Shell")
root = fso.GetParentFolderName(fso.GetParentFolderName(WScript.ScriptFullName))
data = fso.BuildPath(root, ".pronesia")
supervisor = fso.BuildPath(root, "bridge\supervisor.mjs")
logPath = fso.BuildPath(data, "autostart.log")

Sub WriteLog(message)
    On Error Resume Next
    Dim stream
    If Not fso.FolderExists(data) Then fso.CreateFolder data
    Set stream = fso.OpenTextFile(logPath, 8, True, -1)
    stream.WriteLine Now & "  " & message
    stream.Close
End Sub

' True when a ProNesiaCLI bridge already answers on this PC (e.g. started by hand before login finished).
Function BridgeRunning()
    On Error Resume Next
    Dim http
    BridgeRunning = False
    Set http = CreateObject("MSXML2.ServerXMLHTTP.6.0")
    If Err.Number <> 0 Then Err.Clear: Exit Function
    http.setTimeouts 1000, 1000, 1000, 1500
    http.Open "GET", "http://127.0.0.1:38471/health", False
    http.Send
    If Err.Number = 0 Then
        If http.Status = 200 And InStr(http.responseText, """ProNesiaCLI""") > 0 Then BridgeRunning = True
    End If
    Err.Clear
End Function

' Node.js recorded by the installer (or the last "pronesia start"), stored as UTF-16 text.
Function SavedNode()
    On Error Resume Next
    Dim path, stream, value
    SavedNode = ""
    path = fso.BuildPath(data, "node-path.txt")
    If Not fso.FileExists(path) Then Exit Function
    Set stream = fso.OpenTextFile(path, 1, False, -1)
    value = stream.ReadAll
    stream.Close
    If Err.Number <> 0 Then Err.Clear: Exit Function
    value = Replace(Replace(Replace(value, ChrW(65279), ""), vbCr, ""), vbLf, "")
    SavedNode = Trim(value)
End Function

Function FirstExisting(candidates)
    Dim candidate
    FirstExisting = ""
    For Each candidate In candidates
        candidate = Trim(Replace(candidate, """", ""))
        If candidate <> "" Then
            If fso.FileExists(candidate) Then FirstExisting = candidate: Exit Function
        End If
    Next
End Function

' Saved path first, then PATH, then the usual install folders and the installer's portable copy.
Function FindNode()
    Dim list, folder, saved, found
    list = Array()
    saved = SavedNode()
    If saved <> "" Then list = Append(list, saved)
    For Each folder In Split(shell.ExpandEnvironmentStrings("%PATH%"), ";")
        If Trim(folder) <> "" And InStr(folder, "%") = 0 Then list = Append(list, fso.BuildPath(Trim(Replace(folder, """", "")), "node.exe"))
    Next
    list = Append(list, shell.ExpandEnvironmentStrings("%ProgramFiles%\nodejs\node.exe"))
    list = Append(list, shell.ExpandEnvironmentStrings("%LOCALAPPDATA%\Programs\nodejs\node.exe"))
    list = Append(list, fso.BuildPath(root, "node\node.exe"))
    list = Append(list, shell.ExpandEnvironmentStrings("%LOCALAPPDATA%\ProNesiaCLI\node\node.exe"))
    found = FirstExisting(list)
    If saved <> "" And found <> saved Then WriteLog "saved Node.js not found (" & saved & "), using " & found
    FindNode = found
End Function

Function Append(items, value)
    ReDim Preserve items(UBound(items) + 1)
    items(UBound(items)) = value
    Append = items
End Function

If Not fso.FileExists(supervisor) Then
    WriteLog "bridge files missing at " & root & "; run: pronesia install"
    WScript.Quit 1
End If
If BridgeRunning() Then
    WriteLog "bridge already running"
    WScript.Quit 0
End If
node = FindNode()
If node = "" Then
    WriteLog "Node.js not found (saved path, PATH and the usual folders checked); install Node.js 22 LTS or run: pronesia install"
    WScript.Quit 1
End If
shell.CurrentDirectory = root
shell.Run """" & node & """ """ & supervisor & """", 0, False
WriteLog "started supervisor with " & node
