// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

package iplore

// City is a city with its number in GeoNames, 0 if unknown.
type City struct {
	Name       string `json:"name"`
	GeonamesID int64  `json:"geonames_id"`
	Population *int64 `json:"population"`
	District   string `json:"district"`
	Postal     string `json:"postal"`
	Metro      string `json:"metro"`
	Timezone   string `json:"timezone"`
}

// Region is a state or province with its number in GeoNames, 0 if unknown.
type Region struct {
	Name       string `json:"name"`
	ISO        string `json:"iso"`
	GeonamesID int64  `json:"geonames_id"`
}

// Country is a country, EU tells whether it is in the European Union.
type Country struct {
	Code        string `json:"code"`
	Name        string `json:"name"`
	Continent   string `json:"continent"`
	Currency    string `json:"currency"`
	CallingCode string `json:"calling_code"`
	Languages   string `json:"languages"`
	EU          *bool  `json:"eu"`
}

// Place is the estimated location of an address. Accuracy is a radius in kilometers,
// Confidence and CountryConfidence are in percent.
type Place struct {
	Lat               *float64 `json:"lat"`
	Lon               *float64 `json:"lon"`
	Accuracy          *int64   `json:"accuracy"`
	Confidence        *int64   `json:"confidence"`
	CountryConfidence *int64   `json:"country_confidence"`
	City              City     `json:"city"`
	Region            Region   `json:"region"`
	Country           Country  `json:"country"`
}

// Operator is the company behind a network. Since is a year, Tier 1 needs no provider, Cone
// counts the networks reached through it. They are 0 if unknown.
type Operator struct {
	Company    string `json:"company"`
	Category   string `json:"category"`
	Website    string `json:"website"`
	Address    string `json:"address"`
	Country    string `json:"country"`
	AbuseEmail string `json:"abuse_email"`
	Since      int64  `json:"since"`
	Tier       int64  `json:"tier"`
	Cone       int64  `json:"cone"`
}

// Network is the network that announces an address. ASN, Prefix, the length of its route,
// and Year, when it was registered, are 0 if unknown. MobileCode belongs to the company,
// not to the address.
type Network struct {
	ASN        int64    `json:"asn"`
	Handle     string   `json:"handle"`
	Prefix     int64    `json:"prefix"`
	RIR        string   `json:"rir"`
	Country    string   `json:"country"`
	Year       int64    `json:"year"`
	RPKI       string   `json:"rpki"`
	Users      *int64   `json:"users"`
	MobileCode string   `json:"mobile_code"`
	Risk       *float64 `json:"risk"`
	Operator   Operator `json:"operator"`
}

// Abuse tells what an address is used for and which attacks came from it. Risk is from 0
// to 1.
type Abuse struct {
	Risk         *float64 `json:"risk"`
	Threat       string   `json:"threat"`
	Reports      *int64   `json:"reports"`
	LastSeenDays *int64   `json:"last_seen_days"`
	Anonymizer   string   `json:"anonymizer"`
	Evidence     string   `json:"evidence"`
	Provider     string   `json:"provider"`
	CloudRegion  string   `json:"cloud_region"`
	UserType     string   `json:"user_type"`
	Flags        []string `json:"flags"`
}

// Answer is what the databases know about an address. In all types nil means unknown for
// numbers and answers that can truly be zero or false. In other fields zero or empty does.
type Answer struct {
	Place       Place    `json:"place"`
	Network     Network  `json:"network"`
	Abuse       Abuse    `json:"abuse"`
	Special     Special  `json:"special"`
	AddressRisk *float64 `json:"address_risk"`
	NetworkRisk *float64 `json:"network_risk"`
}

// Lookup is an [Answer] with the address and its reverse DNS names.
type Lookup struct {
	IP string `json:"ip"`
	Answer
	PTR []string `json:"ptr"` // nil if not known yet, empty if there are none
}

// Special tells what a reserved address is for. Kind is empty for all others.
type Special struct {
	Kind      string `json:"kind"`
	Network   string `json:"network"`
	Reference string `json:"reference"`
	Reachable bool   `json:"reachable"`
}

// Link leads to another thing, see [Client.Page]. Which facts it has depends on its list.
type Link struct {
	Kind                string    `json:"kind"`
	ID                  string    `json:"id"`
	Name                string    `json:"name"`
	Country             string    `json:"country"`
	Rank                int64     `json:"rank"`
	Cone                int64     `json:"cone"`
	RPKI                string    `json:"rpki"`
	Purpose             string    `json:"purpose"`
	Handle              string    `json:"handle"`
	Region              string    `json:"region"`
	DistanceKm          int64     `json:"distance_km"`
	Date                string    `json:"date"`
	From                string    `json:"from"`
	To                  string    `json:"to"`
	CountrySharePercent *float64  `json:"country_share_percent"`
	IsExit              bool      `json:"is_exit"`
	BytesPerSecond      int64     `json:"bytes_per_second"`
	Count               int64     `json:"count"`
	Address             string    `json:"address"`
	Network             *Link     `json:"network"`
	Position            []float64 `json:"position"`
}

// LinkList is the start of a list, [Client.Entries] has the rest.
type LinkList struct {
	Total  int64  `json:"total"`
	Listed int64  `json:"listed"`
	Items  []Link `json:"items"`
}

// ListPage is a page of 50 entries of a list, [Client.Items] goes through all.
type ListPage struct {
	Total   int64    `json:"total"`
	Unknown []string `json:"unknown"` // domains and AS numbers that no website uses
	Listed  int64    `json:"listed"`
	Page    int      `json:"page"`
	Pages   int      `json:"pages"`
	Next    string   `json:"next"`
	Items   []Link   `json:"items"`
}

// Page describes anything by its facts and lists. An address or a block of addresses has
// all of its answer in Facts, [Client.Address] and [Client.Network] give it types.
type Page struct {
	Kind    string              `json:"kind"`
	ID      string              `json:"id"`
	Summary string              `json:"summary"`
	Facts   map[string]any      `json:"facts"`
	Lists   map[string]LinkList `json:"lists"`
}

// BatchEntry is one answer of [Client.Batch], Error and Message tell why it has none.
type BatchEntry struct {
	Query   string         `json:"query"`
	Kind    string         `json:"kind"`
	ID      string         `json:"id"`
	Error   string         `json:"error"`
	Message string         `json:"message"`
	Facts   map[string]any `json:"facts"`
}

// SharedThing is something that several of the things asked have in common.
type SharedThing struct {
	Kind     string     `json:"kind"`
	ID       string     `json:"id"`
	Name     string     `json:"name"`
	Country  string     `json:"country"`
	SharedBy []SharedBy `json:"shared_by"`
	UsedBy   int64      `json:"used_by"`
	Strength string     `json:"strength"`
}

// SharedBy tells by its position which thing shares it, and in which of its lists.
type SharedBy struct {
	Thing   int64    `json:"thing"`
	FoundIn []string `json:"found_in"`
}

// Shared is the answer of [Client.Shared].
type Shared struct {
	Things  []Link        `json:"things"`
	Unknown []string      `json:"unknown"` // what nothing is known about
	Total   int64         `json:"total"`
	Items   []SharedThing `json:"items"`
}

// Hop is a network on a [NetworkPath] and its relation to the one before.
type Hop struct {
	Network  Link   `json:"network"`
	Relation string `json:"relation"`
}

// NetworkPath is the answer of [Client.Path].
type NetworkPath struct {
	From Link  `json:"from"`
	To   Link  `json:"to"`
	Hops []Hop `json:"hops"`
}

// Group counts the addresses of a [Summary] that have something in common.
type Group struct {
	Kind      string `json:"kind"`
	ID        string `json:"id"`
	Name      string `json:"name"`
	Addresses int64  `json:"addresses"`
	Mentions  int64  `json:"mentions"`
}

// KnownAddress is an address of a [Summary]. ASN is 0 if unknown.
type KnownAddress struct {
	Kind       string   `json:"kind"`
	ID         string   `json:"id"`
	Mentions   int64    `json:"mentions"`
	Risk       *float64 `json:"risk"`
	ASN        int64    `json:"asn"`
	Company    string   `json:"company"`
	Country    string   `json:"country"`
	Anonymizer string   `json:"anonymizer"`
	Threat     string   `json:"threat"`
}

// Summary is the answer of [Client.Summary].
type Summary struct {
	Addresses     int64          `json:"addresses"`
	Mentions      int64          `json:"mentions"`
	LeftOut       int64          `json:"left_out"`
	Special       int64          `json:"special"`
	Anycast       int64          `json:"anycast"`
	Risky         int64          `json:"risky"`
	Countries     []Group        `json:"countries"`
	Networks      []Group        `json:"networks"`
	UserTypes     []Group        `json:"user_types"`
	Services      []Group        `json:"services"`
	Threats       []Group        `json:"threats"`
	Providers     []Group        `json:"providers"`
	Riskiest      []KnownAddress `json:"riskiest"`
	MostMentioned []KnownAddress `json:"most_mentioned"`
}

// NetworkContents counts who the addresses of a network are.
type NetworkContents struct {
	Addresses int64          `json:"addresses"`
	Special   int64          `json:"special"`
	Risky     int64          `json:"risky"`
	UserTypes []Group        `json:"user_types"`
	Services  []Group        `json:"services"`
	Threats   []Group        `json:"threats"`
	Providers []Group        `json:"providers"`
	Riskiest  []KnownAddress `json:"riskiest"`
}

// Contact is a place to report abuse to.
type Contact struct {
	Name              string   `json:"name"`
	URL               string   `json:"url"`
	Email             string   `json:"email"`
	Note              string   `json:"note"`
	Roles             []string `json:"roles"`
	Country           string   `json:"country"`
	IsFilled          bool     `json:"is_filled"`
	IsStandardAddress bool     `json:"is_standard_address"`
	IsRelated         bool     `json:"is_related"`
	IsImportant       bool     `json:"is_important"`
	IsUnknown         bool     `json:"is_unknown"`
}

// Report is the answer of [Client.Report].
type Report struct {
	Address     string    `json:"address"`
	Host        string    `json:"host"`
	Domain      string    `json:"domain"`
	Addresses   []Link    `json:"addresses"`
	Providers   []Contact `json:"providers"`
	Blocklists  []Contact `json:"blocklists"`
	Authorities []Contact `json:"authorities"`
	Detection   Detection `json:"detection"`
}

// Filter is a security filter of a [Detection].
type Filter struct {
	Name      string `json:"name"`
	IsBlocked bool   `json:"is_blocked"`
}

// Detection is the answer of [Client.Detection].
type Detection struct {
	Kind    string   `json:"kind"`
	ID      string   `json:"id"`
	Blocked int64    `json:"blocked"`
	Checked int64    `json:"checked"`
	Filters []Filter `json:"filters"`
}

// Blocklist is a public list of [Listings].
type Blocklist struct {
	Name     string `json:"name"`
	IsListed bool   `json:"is_listed"`
}

// Listings is the answer of [Client.Listings].
type Listings struct {
	Kind       string      `json:"kind"`
	ID         string      `json:"id"`
	Listed     int64       `json:"listed"`
	Checked    int64       `json:"checked"`
	Blocklists []Blocklist `json:"blocklists"`
}

// SimilarDomain is a name that can be mistaken for another. Rank is 0 if it is not popular.
type SimilarDomain struct {
	Kind           string `json:"kind"`
	ID             string `json:"id"`
	Change         string `json:"change"`
	Rank           int64  `json:"rank"`
	Network        Link   `json:"network"`
	HasMail        bool   `json:"has_mail"`
	IsSameOperator bool   `json:"is_same_operator"`
}

// SimilarDomains is the answer of [Client.Similar].
type SimilarDomains struct {
	Kind    string          `json:"kind"`
	ID      string          `json:"id"`
	Checked int64           `json:"checked"`
	Total   int64           `json:"total"`
	Items   []SimilarDomain `json:"items"`
}

// Check is one test of a [DomainCheck], Advice tells how to pass it.
type Check struct {
	ID     string `json:"id"`
	Result string `json:"result"`
	Found  string `json:"found"`
	Advice string `json:"advice"`
}

// DomainCheck is the answer of [Client.Check].
type DomainCheck struct {
	Kind    string  `json:"kind"`
	ID      string  `json:"id"`
	Passed  int64   `json:"passed"`
	Checked int64   `json:"checked"`
	Checks  []Check `json:"checks"`
}

// EmailDomain is what is known about an email domain. Fields that do not apply are empty.
type EmailDomain struct {
	ID           string `json:"id"`
	Type         string `json:"type"` // disposable, forwarding, mailbox, isp, hosting, other
	IsDisposable bool   `json:"is_disposable"`
	Evidence     string `json:"evidence"` // mail_server is the surest, collected_list a hint
	Status       string `json:"status"`
	Service      string `json:"service"`
	MailServer   string `json:"mail_server"`
	Lists        int64  `json:"lists"`
	FirstSeen    string `json:"first_seen"`
	ListedAs     string `json:"listed_as"`
	Name         string `json:"name"`
	Cost         string `json:"cost"`
	Query        string `json:"query"` // what was asked, only if it holds no domain
	Error        string `json:"error"`
	Message      string `json:"message"`
}

// EmailCheck is the answer of [Client.CheckEmail].
type EmailCheck struct {
	EmailDomain
	Kind           string       `json:"kind"`
	CanReceiveMail *bool        `json:"can_receive_mail"` // nil if DNS did not answer
	Exists         *bool        `json:"exists"`           // nil if DNS did not answer
	MailServers    []MailServer `json:"mail_servers"`
	SPF            *MailPolicy  `json:"spf"`
	DMARC          *MailPolicy  `json:"dmarc"`
	Unanswered     []string     `json:"unanswered"`
	Summary        string       `json:"summary"`
}

// MailServer is a mail server and who runs it.
type MailServer struct {
	Host     string `json:"host"`
	Operator *Link  `json:"operator"`
}

// MailPolicy is a DNS record against forged mail and what is wrong with it.
type MailPolicy struct {
	Result string `json:"result"`
	Found  string `json:"found"`
}

// DNSRecord is a DNS record, TTL is in seconds.
type DNSRecord struct {
	Type  string `json:"type"`
	Value string `json:"value"`
	TTL   int64  `json:"ttl"`
}

// DNSRecords is the answer of [Client.DNS].
type DNSRecords struct {
	Host     string      `json:"host"`
	IsSigned bool        `json:"is_signed"`
	Records  []DNSRecord `json:"records"`
}

// Registration is the answer of [Client.Registration]. Registries leave out much: nil and
// empty mean that they do not tell.
type Registration struct {
	Kind          string   `json:"kind"`
	ID            string   `json:"id"`
	Registrar     string   `json:"registrar"`
	RegistrarID   string   `json:"registrar_id"`
	RegistrarURL  string   `json:"registrar_url"`
	Holder        string   `json:"holder"`
	AbuseEmail    string   `json:"abuse_email"`
	AbusePhone    string   `json:"abuse_phone"`
	Registered    string   `json:"registered"`
	Changed       string   `json:"changed"`
	Expires       string   `json:"expires"`
	AgeDays       *int64   `json:"age_days"`
	ExpiresInDays *int64   `json:"expires_in_days"`
	IsNew         *bool    `json:"is_new"`
	Status        []string `json:"status"`
	NameServers   []string `json:"name_servers"`
	IsSigned      *bool    `json:"is_signed"`
}

// Origin is a network that announces a [Route]. Visibility is in percent.
type Origin struct {
	Network    Link   `json:"network"`
	RPKI       string `json:"rpki"`
	Visibility int64  `json:"visibility"`
}

// RouteSummary counts the addresses of a [Route].
type RouteSummary struct {
	AnycastAddresses int64            `json:"anycast_addresses"`
	RiskyAddresses   int64            `json:"risky_addresses"`
	UserTypes        map[string]int64 `json:"user_types"`
	Services         map[string]int64 `json:"services"`
	Threats          map[string]int64 `json:"threats"`
}

// Route is an announced block of addresses.
type Route struct {
	Prefix         string       `json:"prefix"`
	First          string       `json:"first"`
	Addresses      int64        `json:"addresses"`
	NamedAddresses int64        `json:"named_addresses"`
	Origins        []Origin     `json:"origins"`
	Summary        RouteSummary `json:"summary"`
	Cities         []Link       `json:"cities"`
	ReverseDomains []Link       `json:"reverse_domains"`
	Websites       LinkList     `json:"websites"`
}

// Routes is the start of a list of routes.
type Routes struct {
	Total int64   `json:"total"`
	Items []Route `json:"items"`
}

// RegisteredRange is a block of addresses and who holds it.
type RegisteredRange struct {
	Range    string `json:"range"`
	Company  Link   `json:"company"`
	Country  string `json:"country"`
	Registry string `json:"registry"`
	Status   string `json:"status"`
	Created  string `json:"created"`
}

// RegisteredRanges is the start of a list of registered blocks.
type RegisteredRanges struct {
	Total int64             `json:"total"`
	Items []RegisteredRange `json:"items"`
}

// Transfer tells that a block or AS number changed its holder.
type Transfer struct {
	Date         string `json:"date"`
	From         string `json:"from"`
	To           string `json:"to"`
	FromRegistry string `json:"from_registry"`
	ToRegistry   string `json:"to_registry"`
	IsMerger     bool   `json:"is_merger"`
}

// TransferredRange is a block of addresses and its transfers.
type TransferredRange struct {
	Range string     `json:"range"`
	Facts []Transfer `json:"facts"`
}

// TransferredRanges is the start of a list of transferred blocks.
type TransferredRanges struct {
	Total int64              `json:"total"`
	Items []TransferredRange `json:"items"`
}

// Cloud is a cloud with the region of a block of addresses.
type Cloud struct {
	Provider string   `json:"provider"`
	Region   string   `json:"region"`
	Services []string `json:"services"`
}

// CloudRange is a block of addresses of a cloud.
type CloudRange struct {
	Range string  `json:"range"`
	Facts []Cloud `json:"facts"`
}

// CloudRanges is the start of a list of blocks of clouds.
type CloudRanges struct {
	Total int64        `json:"total"`
	Items []CloudRange `json:"items"`
}

// Relay is a server of the Tor network.
type Relay struct {
	Fingerprint    string   `json:"fingerprint"`
	Nickname       string   `json:"nickname"`
	Platform       string   `json:"platform"`
	Flags          []string `json:"flags"`
	FirstSeen      string   `json:"first_seen"`
	BytesPerSecond *int64   `json:"bytes_per_second"`
	IsExit         *bool    `json:"is_exit"`
	IsGuard        *bool    `json:"is_guard"`
}

// RelayRange is an address of Tor relays.
type RelayRange struct {
	Range string  `json:"range"`
	Facts []Relay `json:"facts"`
}

// RelayRanges is the start of a list of Tor relays.
type RelayRanges struct {
	Total int64        `json:"total"`
	Items []RelayRange `json:"items"`
}

// Observation is what our own servers saw an address do. FirstSeen and LastSeen are
// seconds since 1970.
type Observation struct {
	Role       string   `json:"role"`
	Categories []string `json:"categories"`
	FirstSeen  int64    `json:"first_seen"`
	LastSeen   int64    `json:"last_seen"`
	Requests   int64    `json:"requests"`
	RobotsTxt  bool     `json:"robots_txt"`
	Score      int64    `json:"score"`
	UserAgents []string `json:"user_agents"`
}

// ObservedRange is an address our own servers saw.
type ObservedRange struct {
	Range string        `json:"range"`
	Facts []Observation `json:"facts"`
}

// ObservedRanges is the start of a list of addresses our own servers saw.
type ObservedRanges struct {
	Total int64           `json:"total"`
	Items []ObservedRange `json:"items"`
}

// ServerHost is a name of a [Server] and for how many domains it answers.
type ServerHost struct {
	Host          string `json:"host"`
	NameServerFor int64  `json:"name_server_for"`
	MailServerFor int64  `json:"mail_server_for"`
}

// Server tells for how many domains an address runs DNS and mail.
type Server struct {
	HostCount     int64        `json:"host_count"`
	NameServerFor int64        `json:"name_server_for"`
	MailServerFor int64        `json:"mail_server_for"`
	Hosts         []ServerHost `json:"hosts"`
}

// AddressPage is the answer of [Client.Address].
type AddressPage struct {
	Kind           string             `json:"kind"`
	ID             string             `json:"id"`
	IP             string             `json:"ip"`
	Summary        string             `json:"summary"`
	Place          Place              `json:"place"`
	Network        Network            `json:"network"`
	Abuse          Abuse              `json:"abuse"`
	PTR            []string           `json:"ptr"`
	Special        Special            `json:"special"`
	AddressRisk    *float64           `json:"address_risk"`
	NetworkRisk    *float64           `json:"network_risk"`
	Categories     []string           `json:"categories"`
	Routes         []Route            `json:"routes"`
	Registered     []RegisteredRange  `json:"registered"`
	Transfers      []TransferredRange `json:"transfers"`
	Clouds         []CloudRange       `json:"clouds"`
	Relays         []RelayRange       `json:"relays"`
	Observed       []ObservedRange    `json:"observed"`
	Server         Server             `json:"server"`
	Websites       LinkList           `json:"websites"`
	NearbyWebsites LinkList           `json:"nearby_websites"`
}

// NetworkPage is the answer of [Client.Network].
type NetworkPage struct {
	Kind             string             `json:"kind"`
	ID               string             `json:"id"`
	Summary          string             `json:"summary"`
	Prefix           string             `json:"prefix"`
	Last             string             `json:"last"`
	Addresses        int64              `json:"addresses"`
	Routes           []Route            `json:"routes"`
	MoreSpecific     Routes             `json:"more_specific"`
	Registered       []RegisteredRange  `json:"registered"`
	RegisteredInside RegisteredRanges   `json:"registered_inside"`
	Transfers        []TransferredRange `json:"transfers"`
	TransfersInside  TransferredRanges  `json:"transfers_inside"`
	Clouds           []CloudRange       `json:"clouds"`
	CloudsInside     CloudRanges        `json:"clouds_inside"`
	Relays           RelayRanges        `json:"relays"`
	Observed         ObservedRanges     `json:"observed"`
	Websites         LinkList           `json:"websites"`
	FirstAddress     Lookup             `json:"first_address"`
	Names            [][2]string        `json:"names"`
	Contents         NetworkContents    `json:"contents"`
}

// Accuracy is how well locations fit where the truth is known.
type Accuracy struct {
	TestedRanges           int64   `json:"tested_ranges"`
	RightCountryPercent    float64 `json:"right_country_percent"`
	RightCityPercent       float64 `json:"right_city_percent"`
	Within50KmPercent      float64 `json:"within_50_km_percent"`
	WithCoordinatesPercent float64 `json:"with_coordinates_percent"`
	WithinAccuracyPercent  float64 `json:"within_accuracy_percent"`
	MedianErrorKm          float64 `json:"median_error_km"`
	ErrorKmOf90Percent     float64 `json:"error_km_of_90_percent"`
}

// Download is a file for offline use.
type Download struct {
	Name        string `json:"name"`
	Description string `json:"description"`
	URL         string `json:"url"`
	Bytes       int64  `json:"bytes"`
	Modified    int64  `json:"modified"` // seconds since 1970
	SHA256      string `json:"sha256"`
}

// Source is a source of the data and its license.
type Source struct {
	Name          string `json:"name"`
	License       string `json:"license"`
	LicenseURL    string `json:"license_url"`
	CommercialUse string `json:"commercial_use"`
	Terms         string `json:"terms"`
	Published     string `json:"published"`
	Fetched       string `json:"fetched"`
}

// Sources is the answer of [Client.Sources].
type Sources struct {
	Built    string         `json:"built"`
	Accuracy map[string]any `json:"accuracy"`
	Sources  []Source       `json:"sources"`
}
