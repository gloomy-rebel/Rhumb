# Rhumb, English. Each message has an id, then its text. Values look like { $name }.

location-denied = Rhumb isn't allowed to know where you are. You can allow it in the system's privacy settings.
location-off = Location Services are turned off. You can turn them on in the system's privacy settings.
location-unavailable = Your location can't be found on this computer.
location = Location
tilt-map = Tilt the map
look-down = Look straight down
zoom-in = Zoom in
zoom-out = Zoom out
go-to-location = Go to my location
finding-location = Finding your location…
hide-message = Hide the message
show-location = Show my location
face-north = Face north
map-style = Map style
credit-osm = OpenStreetMap contributors
credit-imagery = EOxCloudless 2016 by EOX IT Services GmbH
credit-elevation = Elevation by Mapterhorn and its sources
credit-search = Photon search by komoot
credit-routes = Valhalla routes by FOSSGIS
credit-transit = Public transport by Transitous
credit-wikipedia = Wikipedia and Wikidata
credit-typeface = Inter typeface
credits-intro = Map, imagery, elevation, search, place details and type by:
credits-imagery-note = Imagery contains modified Copernicus Sentinel data 2016 & 2017 (CC BY 4.0).
offline-areas-work = The map service can't be reached. Downloaded areas still work.
offline-trying = The map service can't be reached. Trying again…
today = Today
tomorrow = Tomorrow
yesterday = Yesterday
date = { $weekday } { $day } { $month }
minutes = { $minutes } min
hours = { $hours } h
hours-minutes = { $hours } h { $minutes } min
monday = Mon
tuesday = Tue
wednesday = Wed
thursday = Thu
friday = Fri
saturday = Sat
sunday = Sun
january = Jan
february = Feb
march = Mar
april = Apr
may = May
june = Jun
july = Jul
august = Aug
september = Sep
october = Oct
november = Nov
december = Dec
style-automatic = Automatic
style-daylight = Daylight
style-midnight = Midnight
style-quiet = Quiet
style-satellite = Satellite
style-hybrid = Hybrid
gpx-file = GPX file
file-not-made = The file could not be made.
png-picture = PNG picture
picture-not-made = The picture could not be made.
saved = Saved { $file }.
route-name = { $from } to { $to }
route = Route
the-destination = the destination
ride-to = { $line } towards { $towards } to { $to }
walk-to = Walk to { $to }
save-title = Save { $name }
not-saved = { $file } could not be saved.
transit-off = Public transport is turned off in the settings.
transit-busy = The public transport service is busy. Try again in a moment.
transit-unreachable = The public transport service can't be reached.
transit-none = No connection was found for this time. Try another time.
transit-unreadable = The public transport service sent an answer Rhumb can't read.
routes-off = Directions are turned off in the settings.
routes-busy = The route service is busy. Try again in a moment.
routes-unreachable = The route service can't be reached.
routes-too-far = These places are too far apart for this way of travelling.
routes-no-road = There is no road or path near one of these places.
routes-none = No route connects these places.
routes-unreadable = The route service sent an answer Rhumb can't read.
no-places = No places found.
coordinates = Coordinates
same-place = The start and the destination are the same place.
directions = Directions
transit-skips-stops = Public transport goes straight to the destination, without the stops on the way.
stop-hint = Type a place or an address, or click the map.
finding-way = Finding the best way…
times-local = Times are local. Green ones are live.
drive = Drive
walk = Walk
cycle = Cycle
transit = Transit
start = Start
destination = Destination
stop-on-way = Stop on the way
add-stop = Add stop
options = Options
avoid-tolls = Avoid tolls
avoid-highways = Avoid highways
avoid-ferries = Avoid ferries
via = via { $road }
tolls = tolls
ferry = ferry
no-traffic = Times don't include traffic.
save-as = Save as
picture = Picture
leave-now = Leave now
leave-at = Leave at
arrive-by = Arrive by
changes =
    { $changes ->
        [0] No changes
        [one] 1 change
       *[other] { $changes } changes
    }
from-stop = from { $name }
on-foot = On foot, { $distance }
earlier = Earlier
later = Later
stops =
    { $stops ->
        [0] Non-stop
        [one] 1 stop
       *[other] { $stops } stops
    }
towards = towards { $headsign }
cancelled = Cancelled
highest-point = Highest point { $height }
bus = Bus
coach = Coach
tram = Tram
subway = Subway
ferry-line = Ferry
plane = Plane
lift = Lift
line = Line
train = Train
platform = Platform { $track }
now = Now
departures = Departures
search-off = Online search is turned off in the settings.
search-busy = The search service is busy. Try again in a moment.
search-unreachable = The search service can't be reached.
search-unreadable = The search service sent an answer Rhumb can't read.
dropped-pin = Dropped pin
search-shortcut = Ctrl K
search-placeholder = Search for a place or address
kind-in-city = { $kind } in { $city }
looking-up-departures = Looking up departures…
departures-failed = Departures can't be loaded right now.
looking-up-details = Looking up details…
details-failed = Opening hours and website can't be loaded right now.
copied = Copied
address = Address
website = Website
phone = Phone
plus-code = Plus Code
link-to-share = Link to share
copy-link = Copy link
for-other-apps = For other map apps
copy-geo = Copy geo address
recent = Recent
clear = Clear
search-for = Search for “{ $query }”
searching = Searching…
always-open = Always open
open-until = Open · closes { $time }
open = Open
closed-until = Closed · opens { $time }
closed = Closed
hours-vary = Hours may vary
wikipedia-licence = Wikipedia, CC BY-SA
photo-credit = Photo credit
favourites = Favourites
collection = Collection
places-file = Places
new-collection = New collection
export-title = Export { $name }
no-places-in-file = { $file } holds no places.
not-imported = { $file } could not be imported.
imported =
    Added { $count ->
        [one] 1 place
       *[other] { $count } places
    } from { $file }.
imported-skipped =
    Rhumb keeps places only, so { $count ->
        [one] 1 line, area or track was
       *[other] { $count } lines, areas or tracks were
    } left out.
import-places = Import places
gpx-or-geojson = GPX or GeoJSON
too-large = { $file } is too large to import.
unreadable-file = { $file } can't be read.
reads-gpx = Rhumb reads GPX and GeoJSON files.
may-be-damaged = It may be damaged.
show-all = Show all { $count }
show = Show
import = Import
new = New
collections = Collections
collections-hint = Keep places together, or import them from GPX and GeoJSON files.
collection-name = Name of the collection
done = Done
places =
    { $count ->
        [one] 1 place
       *[other] { $count } places
    }
favourites-hint = Save a place with the star on its card.
collection-hint = Add a place from its card, with Add to.
export-as = Export as
rename = Rename
delete = Delete
delete-collection = Delete “{ $name }”? Places that are favourites or in other collections stay.
cancel = Cancel
saved-place = Saved
save = Save
add-to = Add to
add-to-collection = Add to a collection
add-note = Add a note
area-incomplete = This area needs more than one download may fetch. Resume it to download the rest.
download-stopped = The download stopped because the map service can't be reached. Resume it when you're online.
area-not-saved = The area can't be saved.
area-not-deleted = The area can't be deleted.
download = Download
offline-maps = Offline maps
offline-unavailable = Offline maps can't be kept on this computer.
offline-hint = Download an area to see the map and search it without a network.
downloading = Downloading · { $share } % · { $size }
incomplete = Incomplete · { $size }
map-area = Map area
stop = Stop
resume = Resume
download-estimate = About { $size } · { $tiles } tiles
area-too-large = Too large to download at once. Zoom in to choose a smaller area.
look-down-to-frame = Look straight down to frame an area.
download-area = Download this area
frame-area = Move and zoom the map to frame it.
less-than-tenth = Less than 0.1 MB
thousands-separator = { "," }

problem = Something went wrong
settings-damaged = Some settings could not be understood and are not used: { $names }. Changes to the settings will not be saved until the file is corrected: { $file }
settings-unreadable = The settings could not be read, so the usual ones are used. Changes to them will not be saved. The file is { $file }
settings-not-saved = The settings could not be saved to { $file }
library-newer = Your favourites and collections were saved by a newer version of Rhumb. This version can't open them, and places you save now will be lost when you close Rhumb. The file was left alone: { $file }
library-damaged = Your favourites and collections could not be opened. Places you save now will be lost when you close Rhumb. The file was left alone: { $file }
library-failed = Your saved places could not be read or changed. The last change may not have been saved.
areas-newer = Your downloaded areas were made by a newer version of Rhumb and can't be used in this one. The file was left alone: { $file }
areas-damaged = Your downloaded areas could not be opened, and new ones can't be downloaded. The file was left alone: { $file }
