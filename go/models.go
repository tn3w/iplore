// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

package iplore

// Numbers and answers that can truly be zero or false are pointers, nil means unknown. In
// all other fields zero or empty means unknown.

type City struct {
	Name       string `json:"name"`
	GeonamesID int    `json:"geonames_id"`
	Population *int   `json:"population"`
	District   string `json:"district"`
	Postal     string `json:"postal"`
	Metro      string `json:"metro"`
	Timezone   string `json:"timezone"`
}

type Region struct {
	Name       string `json:"name"`
	ISO        string `json:"iso"`
	GeonamesID int    `json:"geonames_id"`
}

type Country struct {
	Code        string `json:"code"`
	Name        string `json:"name"`
	Continent   string `json:"continent"`
	Currency    string `json:"currency"`
	CallingCode string `json:"calling_code"`
	Languages   string `json:"languages"`
	EU          *bool  `json:"eu"`
}

type Place struct {
	Lat        *float64 `json:"lat"`
	Lon        *float64 `json:"lon"`
	Accuracy   *int     `json:"accuracy"`
	Confidence *int     `json:"confidence"`
	City       City     `json:"city"`
	Region     Region   `json:"region"`
	Country    Country  `json:"country"`
}

type Operator struct {
	Company    string `json:"company"`
	Category   string `json:"category"`
	Website    string `json:"website"`
	Address    string `json:"address"`
	Country    string `json:"country"`
	AbuseEmail string `json:"abuse_email"`
	Since      int    `json:"since"`
	Tier       int    `json:"tier"`
	Cone       int    `json:"cone"`
}

type Network struct {
	ASN        int      `json:"asn"`
	Handle     string   `json:"handle"`
	Prefix     int      `json:"prefix"`
	RIR        string   `json:"rir"`
	Country    string   `json:"country"`
	Year       int      `json:"year"`
	RPKI       string   `json:"rpki"`
	Users      *int     `json:"users"`
	MobileCode string   `json:"mobile_code"`
	Risk       *float64 `json:"risk"`
	Operator   Operator `json:"operator"`
}

type Abuse struct {
	Risk         *float64 `json:"risk"`
	Threat       string   `json:"threat"`
	Reports      *int     `json:"reports"`
	LastSeenDays *int     `json:"last_seen_days"`
	Anonymizer   string   `json:"anonymizer"`
	Evidence     string   `json:"evidence"`
	Provider     string   `json:"provider"`
	CloudRegion  string   `json:"cloud_region"`
	UserType     string   `json:"user_type"`
	Flags        []string `json:"flags"`
}

type Answer struct {
	Place       Place    `json:"place"`
	Network     Network  `json:"network"`
	Abuse       Abuse    `json:"abuse"`
	Special     Special  `json:"special"`
	AddressRisk *float64 `json:"address_risk"`
	NetworkRisk *float64 `json:"network_risk"`
}

type Lookup struct {
	IP string `json:"ip"`
	Answer
	PTR []string `json:"ptr"`
}

type Special struct {
	Kind      string `json:"kind"`
	Network   string `json:"network"`
	Reference string `json:"reference"`
	Reachable bool   `json:"reachable"`
}

type Link struct {
	Kind     string    `json:"kind"`
	ID       string    `json:"id"`
	Name     string    `json:"name"`
	Country  string    `json:"country"`
	Note     string    `json:"note"`
	Count    int       `json:"count"`
	Address  string    `json:"address"`
	Network  *Link     `json:"network"`
	Position []float64 `json:"position"`
}

type LinkList struct {
	Total  int    `json:"total"`
	Listed int    `json:"listed"`
	Items  []Link `json:"items"`
}

type ListPage struct {
	Total   int      `json:"total"`
	Unknown []string `json:"unknown"` // what the filters misspelled
	Listed  int      `json:"listed"`
	Page    int      `json:"page"`
	Pages   int      `json:"pages"`
	Next    string   `json:"next"`
	Items   []Link   `json:"items"`
}

type Page struct {
	Kind    string              `json:"kind"`
	ID      string              `json:"id"`
	Summary string              `json:"summary"`
	Facts   map[string]any      `json:"facts"`
	Lists   map[string]LinkList `json:"lists"`
}

type BatchEntry struct {
	Query   string         `json:"query"`
	Kind    string         `json:"kind"`
	ID      string         `json:"id"`
	Error   string         `json:"error"`
	Message string         `json:"message"`
	Facts   map[string]any `json:"facts"`
}

type SharedThing struct {
	Kind     string     `json:"kind"`
	ID       string     `json:"id"`
	Name     string     `json:"name"`
	Country  string     `json:"country"`
	SharedBy []SharedBy `json:"shared_by"`
	UsedBy   int        `json:"used_by"`
	Strength string     `json:"strength"`
}

type SharedBy struct {
	Thing   int      `json:"thing"`
	FoundIn []string `json:"found_in"`
}

type Shared struct {
	Things  []Link        `json:"things"`
	Unknown []string      `json:"unknown"` // what nothing is known about
	Total   int           `json:"total"`
	Items   []SharedThing `json:"items"`
}

type Hop struct {
	Network  Link   `json:"network"`
	Relation string `json:"relation"`
}

type NetworkPath struct {
	From Link  `json:"from"`
	To   Link  `json:"to"`
	Hops []Hop `json:"hops"`
}

type Group struct {
	Kind      string `json:"kind"`
	ID        string `json:"id"`
	Name      string `json:"name"`
	Addresses int    `json:"addresses"`
	Mentions  int    `json:"mentions"`
}

type KnownAddress struct {
	Kind       string   `json:"kind"`
	ID         string   `json:"id"`
	Mentions   int      `json:"mentions"`
	Risk       *float64 `json:"risk"`
	ASN        int      `json:"asn"`
	Company    string   `json:"company"`
	Country    string   `json:"country"`
	Anonymizer string   `json:"anonymizer"`
	Threat     string   `json:"threat"`
}

type Summary struct {
	Addresses     int            `json:"addresses"`
	Mentions      int            `json:"mentions"`
	LeftOut       int            `json:"left_out"`
	Special       int            `json:"special"`
	Anycast       int            `json:"anycast"`
	Risky         int            `json:"risky"`
	Countries     []Group        `json:"countries"`
	Networks      []Group        `json:"networks"`
	UserTypes     []Group        `json:"user_types"`
	Services      []Group        `json:"services"`
	Threats       []Group        `json:"threats"`
	Providers     []Group        `json:"providers"`
	Riskiest      []KnownAddress `json:"riskiest"`
	MostMentioned []KnownAddress `json:"most_mentioned"`
}

type NetworkContents struct {
	Addresses int            `json:"addresses"`
	Special   int            `json:"special"`
	Risky     int            `json:"risky"`
	UserTypes []Group        `json:"user_types"`
	Services  []Group        `json:"services"`
	Threats   []Group        `json:"threats"`
	Providers []Group        `json:"providers"`
	Riskiest  []KnownAddress `json:"riskiest"`
}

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

type Filter struct {
	Name      string `json:"name"`
	IsBlocked bool   `json:"is_blocked"`
}

type Detection struct {
	Kind    string   `json:"kind"`
	ID      string   `json:"id"`
	Blocked int      `json:"blocked"`
	Checked int      `json:"checked"`
	Filters []Filter `json:"filters"`
}

type Blocklist struct {
	Name     string `json:"name"`
	IsListed bool   `json:"is_listed"`
}

type Listings struct {
	Kind       string      `json:"kind"`
	ID         string      `json:"id"`
	Listed     int         `json:"listed"`
	Checked    int         `json:"checked"`
	Blocklists []Blocklist `json:"blocklists"`
}

type SimilarDomain struct {
	Kind           string `json:"kind"`
	ID             string `json:"id"`
	Change         string `json:"change"`
	Rank           int    `json:"rank"`
	Network        Link   `json:"network"`
	HasMail        bool   `json:"has_mail"`
	IsSameOperator bool   `json:"is_same_operator"`
}

type SimilarDomains struct {
	Kind    string          `json:"kind"`
	ID      string          `json:"id"`
	Checked int             `json:"checked"`
	Total   int             `json:"total"`
	Items   []SimilarDomain `json:"items"`
}

type Check struct {
	ID     string `json:"id"`
	Result string `json:"result"`
	Found  string `json:"found"`
	Advice string `json:"advice"`
}

type DomainCheck struct {
	Kind    string  `json:"kind"`
	ID      string  `json:"id"`
	Passed  int     `json:"passed"`
	Checked int     `json:"checked"`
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
	Lists        int    `json:"lists"`
	FirstSeen    string `json:"first_seen"`
	ListedAs     string `json:"listed_as"`
	Name         string `json:"name"`
	Cost         string `json:"cost"`
	Query        string `json:"query"` // what was asked, only if it holds no domain
	Error        string `json:"error"`
}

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

type MailServer struct {
	Host     string `json:"host"`
	Operator *Link  `json:"operator"`
}

type MailPolicy struct {
	Result string `json:"result"`
	Found  string `json:"found"`
}

type DNSRecord struct {
	Type  string `json:"type"`
	Value string `json:"value"`
	TTL   int    `json:"ttl"`
}

type DNSRecords struct {
	Host     string      `json:"host"`
	IsSigned bool        `json:"is_signed"`
	Records  []DNSRecord `json:"records"`
}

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
	AgeDays       int      `json:"age_days"`
	ExpiresInDays int      `json:"expires_in_days"`
	IsNew         bool     `json:"is_new"`
	Status        []string `json:"status"`
	NameServers   []string `json:"name_servers"`
	IsSigned      bool     `json:"is_signed"`
}

type Origin struct {
	Network    Link   `json:"network"`
	RPKI       string `json:"rpki"`
	Visibility int    `json:"visibility"`
}

type RouteSummary struct {
	AnycastAddresses int            `json:"anycast_addresses"`
	RiskyAddresses   int            `json:"risky_addresses"`
	UserTypes        map[string]int `json:"user_types"`
	Services         map[string]int `json:"services"`
	Threats          map[string]int `json:"threats"`
}

type Route struct {
	Prefix         string       `json:"prefix"`
	First          string       `json:"first"`
	Addresses      int          `json:"addresses"`
	NamedAddresses int          `json:"named_addresses"`
	Origins        []Origin     `json:"origins"`
	Summary        RouteSummary `json:"summary"`
	Cities         []Link       `json:"cities"`
	ReverseDomains []Link       `json:"reverse_domains"`
	Websites       LinkList     `json:"websites"`
}

type Routes struct {
	Total int     `json:"total"`
	Items []Route `json:"items"`
}

type RegisteredRange struct {
	Range    string `json:"range"`
	Company  Link   `json:"company"`
	Country  string `json:"country"`
	Registry string `json:"registry"`
	Status   string `json:"status"`
	Created  string `json:"created"`
}

type RegisteredRanges struct {
	Total int               `json:"total"`
	Items []RegisteredRange `json:"items"`
}

type Transfer struct {
	Date         string `json:"date"`
	From         string `json:"from"`
	To           string `json:"to"`
	FromRegistry string `json:"from_registry"`
	ToRegistry   string `json:"to_registry"`
	IsMerger     bool   `json:"is_merger"`
}

type TransferredRange struct {
	Range string     `json:"range"`
	Facts []Transfer `json:"facts"`
}

type TransferredRanges struct {
	Total int                `json:"total"`
	Items []TransferredRange `json:"items"`
}

type Cloud struct {
	Provider string   `json:"provider"`
	Region   string   `json:"region"`
	Services []string `json:"services"`
}

type CloudRange struct {
	Range string  `json:"range"`
	Facts []Cloud `json:"facts"`
}

type CloudRanges struct {
	Total int          `json:"total"`
	Items []CloudRange `json:"items"`
}

type Relay struct {
	Fingerprint    string   `json:"fingerprint"`
	Nickname       string   `json:"nickname"`
	Platform       string   `json:"platform"`
	Flags          []string `json:"flags"`
	FirstSeen      string   `json:"first_seen"`
	BytesPerSecond int      `json:"bytes_per_second"`
	IsExit         bool     `json:"is_exit"`
	IsGuard        bool     `json:"is_guard"`
}

type RelayRange struct {
	Range string  `json:"range"`
	Facts []Relay `json:"facts"`
}

type RelayRanges struct {
	Total int          `json:"total"`
	Items []RelayRange `json:"items"`
}

type Observation struct {
	Role       string   `json:"role"`
	Categories []string `json:"categories"`
	FirstSeen  int      `json:"first_seen"`
	LastSeen   int      `json:"last_seen"`
	Requests   int      `json:"requests"`
	RobotsTxt  bool     `json:"robots_txt"`
	Score      int      `json:"score"`
	UserAgents []string `json:"user_agents"`
}

type ObservedRange struct {
	Range string        `json:"range"`
	Facts []Observation `json:"facts"`
}

type ObservedRanges struct {
	Total int             `json:"total"`
	Items []ObservedRange `json:"items"`
}

type ServerHost struct {
	Host          string `json:"host"`
	NameServerFor int    `json:"name_server_for"`
	MailServerFor int    `json:"mail_server_for"`
}

type Server struct {
	HostCount     int          `json:"host_count"`
	NameServerFor int          `json:"name_server_for"`
	MailServerFor int          `json:"mail_server_for"`
	Hosts         []ServerHost `json:"hosts"`
}

type AddressPage struct {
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

type NetworkPage struct {
	Summary          string             `json:"summary"`
	Prefix           string             `json:"prefix"`
	Last             string             `json:"last"`
	Addresses        int                `json:"addresses"`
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

type Accuracy struct {
	TestedRanges           int     `json:"tested_ranges"`
	RightCountryPercent    float64 `json:"right_country_percent"`
	RightCityPercent       float64 `json:"right_city_percent"`
	Within50KmPercent      float64 `json:"within_50_km_percent"`
	WithCoordinatesPercent float64 `json:"with_coordinates_percent"`
	WithinAccuracyPercent  float64 `json:"within_accuracy_percent"`
	MedianErrorKm          float64 `json:"median_error_km"`
	ErrorKmOf90Percent     float64 `json:"error_km_of_90_percent"`
}

type Download struct {
	Name        string `json:"name"`
	Description string `json:"description"`
	URL         string `json:"url"`
	Bytes       int64  `json:"bytes"`
	Modified    int64  `json:"modified"` // seconds since 1970
	SHA256      string `json:"sha256"`
}

type Source struct {
	Name          string `json:"name"`
	License       string `json:"license"`
	LicenseURL    string `json:"license_url"`
	CommercialUse string `json:"commercial_use"`
	Terms         string `json:"terms"`
	Published     string `json:"published"`
	Fetched       string `json:"fetched"`
}

type Sources struct {
	Built    string         `json:"built"`
	Accuracy map[string]any `json:"accuracy"`
	Sources  []Source       `json:"sources"`
}
