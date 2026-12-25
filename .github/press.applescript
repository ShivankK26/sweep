-- Presses the last button (AXButton) or checkbox (AXCheckBox) of the app's window, or of
-- its sheet if there is one. For screenshots. System Events does not see the labels that
-- SwiftUI gives them, so this goes by their order.
property lastFound : missing value

on readAttribute(anElement, attributeName)
	try
		tell application "System Events" to set theValue to value of attribute attributeName of anElement
		if theValue is missing value then return ""
		return theValue
	on error
		return ""
	end try
end readAttribute

on search(anElement, wantedRole)
	if readAttribute(anElement, "AXRole") is wantedRole then set lastFound to anElement
	set theChildren to readAttribute(anElement, "AXChildren")
	if class of theChildren is list then
		repeat with aChild in theChildren
			search(contents of aChild, wantedRole)
		end repeat
	end if
end search

on run argv
	set wantedRole to item 1 of argv
	tell application "System Events" to tell process "Sweep"
		set thePlace to window 1
		if exists sheet 1 of window 1 then set thePlace to sheet 1 of window 1
	end tell
	search(thePlace, wantedRole)
	if lastFound is missing value then error "There is no " & wantedRole
	tell application "System Events" to perform action "AXPress" of lastFound
	return "Pressed the last " & wantedRole
end run
