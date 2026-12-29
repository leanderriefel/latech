#pragma once

// UTF-16BE destinations from latech-pdf/src/paint/ams.blood, with the
// stock glyphtounicode.tex 2.95 overrides that paint.blood applies first.
typedef struct {
    const char *name, *hex;
} PdfAmsGlyph;

static const PdfAmsGlyph pdf_msam[] = {
    {"squaredot", "22A1"}, {"squareplus", "229E"}, {"squaremultiply", "22A0"}, {"square", "25A1"},
    {"squaresolid", "25A0"}, {"squaresmallsolid", "00B7"}, {"diamondsolid", "2666"}, {"clockwise", "27F3"},
    {"anticlockwise", "27F2"}, {"harpoonleftright", "21CC"}, {"harpoonrightleft", "21CB"},
    {"squareminus", "229F"}, {"forces", "22A9"}, {"forcesbar", "22AA"}, {"satisfies", "22A8"},
    {"dblarrowheadright", "21A0"}, {"dblarrowheadleft", "219E"}, {"dblarrowleft", "21D4"},
    {"dblarrowright", "21D2"}, {"dblarrowup", "21C8"}, {"dblarrowdwn", "21CA"}, {"harpoonupright", "21BE"},
    {"harpoondownright", "21C2"}, {"harpoonupleft", "21BF"}, {"harpoondownleft", "21C3"},
    {"arrowtailright", "21A3"}, {"arrowtailleft", "21A2"}, {"arrowparrleftright", "21C6"},
    {"arrowparrrightleft", "21C4"}, {"shiftleft", "21B0"}, {"shiftright", "21B1"}, {"squiggleright", "21DD"},
    {"squiggleleftright", "21AD"}, {"curlyleft", "21AB"}, {"curlyright", "21AC"}, {"circleequal", "229C"},
    {"followsorequal", "227F"}, {"greaterorsimilar", "2273"}, {"greaterorapproxeql", "2A86"},
    {"multimap", "22B8"}, {"equalsdots", "2251"}, {"defines", "225C"}, {"precedesorequal", "227E"},
    {"lessorsimilar", "2272"}, {"lessorapproxeql", "2A85"}, {"equalorless", "2A95"}, {"equalorgreater", "2A96"},
    {"equalorprecedes", "22DE"}, {"equalorfollows", "22DF"}, {"precedesorcurly", "227C"},
    {"lessdblequal", "2266"}, {"lessorequalslant", "2A7D"}, {"primereverse", "2035"}, {"axisshort", "002D"},
    {"equaldotrightleft", "2253"}, {"equaldotleftright", "2252"}, {"followsorcurly", "227D"},
    {"greaterdblequal", "2267"}, {"greaterorequalslant", "2A7E"}, {"squareimage", "228F"},
    {"squareoriginal", "2290"}, {"triangleright", "25B7"}, {"triangleleft", "25C1"},
    {"trianglerightequal", "22B5"}, {"triangleleftequal", "22B4"}, {"star", "22C6"}, {"between", "226C"},
    {"triangledownsld", "25BC"}, {"trianglerightsld", "25B6"}, {"triangleleftsld", "25C0"},
    {"arrowaxisright", "2192"}, {"arrowaxisleft", "2190"}, {"triangle", "25B3"}, {"trianglesolid", "25B2"},
    {"triangleinv", "25BD"}, {"ringinequal", "2256"}, {"lessequalgreater", "22DA"}, {"greaterlessequal", "22DB"},
    {"lessdbleqlgreater", "2A8B"}, {"greaterdbleqlless", "2A8C"}, {"Yen", "00A5"}, {"arrowtripleright", "21DB"},
    {"arrowtripleleft", "21DA"}, {"check", "2713"}, {"orunderscore", "22BB"}, {"nand", "22BC"},
    {"perpcorrespond", "2A5E"}, {"measuredangle", "2221"}, {"sphericalangle", "2222"}, {"smile", "2323"},
    {"frown", "2322"}, {"subsetdbl", "22D0"}, {"supersetdbl", "22D1"}, {"uniondbl", "22D3"},
    {"intersectiondbl", "22D2"}, {"uprise", "22CF"}, {"downfall", "22CE"}, {"multiopenleft", "22CB"},
    {"multiopenright", "22CC"}, {"subsetdblequal", "2AC5"}, {"supersetdblequal", "2AC6"}, {"difference", "224F"},
    {"geomequivalent", "224E"}, {"muchless", "226A"}, {"muchgreater", "226B"}, {"rightanglenw", "231C"},
    {"rightanglene", "231D"}, {"circleR", "00AE"}, {"circleS", "24C8"}, {"fork", "22D4"}, {"dotplus", "2214"},
    {"revsimilar", "223D"}, {"revasymptequal", "22CD"}, {"rightanglesw", "231E"}, {"rightanglese", "231F"},
    {"maltesecross", "2720"}, {"complement", "2201"}, {"intercal", "22BA"}, {"circlering", "229A"},
    {"circleasterisk", "229B"}, {"circleminus", "2296"},
    {}
};

static const PdfAmsGlyph pdf_msbm[] = {
    {"lessornotequal", "2268"}, {"lessornotdbleql", "2268"}, {"greaterornotequal", "2269"},
    {"greaterornotdbleql", "2269"}, {"notlessequal", "2270"}, {"notgreaterequal", "2271"}, {"notfollows", "2281"},
    {"notlessorslnteql", "2A7D0338"}, {"notgreaterorslnteql", "2A7E0338"}, {"lessnotequal", "2A87"},
    {"greaternotequal", "2A88"}, {"notprecedesoreql", "2AAF0338"}, {"notfollowsoreql", "2AB00338"},
    {"precedeornoteqvlnt", "22E8"}, {"followornoteqvlnt", "22E9"}, {"lessornotsimilar", "22E6"},
    {"greaterornotsimilar", "22E7"}, {"notlessdblequal", "22660338"}, {"notgreaterdblequal", "22670338"},
    {"precedenotslnteql", "2AB5"}, {"follownotslnteql", "2AB6"}, {"precedenotdbleqv", "2AB9"},
    {"follownotdbleqv", "2ABA"}, {"lessnotdblequal", "2A89"}, {"greaternotdblequal", "2A8A"},
    {"notsimilar", "2241"}, {"notapproxequal", "2247"}, {"upslope", "29F8"}, {"downslope", "29F9"},
    {"notsubsetoreql", "228A"}, {"subsetnoteql", "228A"}, {"notsupersetoreql", "228B"},
    {"supersetnoteql", "228B"}, {"notsubsetordbleql", "2AC50338"}, {"notsupersetordbleql", "2AC60338"},
    {"subsetornotdbleql", "2ACB"}, {"subsetornoteql", "2ACB"}, {"supersetornotdbleql", "2ACC"},
    {"supersetornoteql", "2ACC"}, {"notsubseteql", "2288"}, {"notsuperseteql", "2289"}, {"notbar", "2224"},
    {"notshortbar", "2224"}, {"notshortparallel", "2226"}, {"notturnstile", "22AC"}, {"notforces", "22AE"},
    {"notsatisfies", "22AD"}, {"notforcesextra", "22AF"}, {"nottriangeqlright", "22ED"},
    {"nottriangeqlleft", "22EC"}, {"nottriangleleft", "22EA"}, {"nottriangleright", "22EB"},
    {"notarrowleft", "219A"}, {"notarrowright", "219B"}, {"notdblarrowleft", "21CD"},
    {"notdblarrowright", "21CF"}, {"notdblarrowboth", "21CE"}, {"notarrowboth", "21AE"},
    {"dividemultiply", "22C7"}, {"notexistential", "2204"}, {"hatwide", "0302"}, {"hatwider", "0302"},
    {"tildewide", "0303"}, {"tildewider", "0303"}, {"Finv", "2132"}, {"Gmir", "2141"}, {"Omegainv", "2127"},
    {"equalorsimilar", "2242"}, {"beth", "2136"}, {"gimel", "05D2"}, {"daleth", "2138"}, {"lessdot", "22D6"},
    {"greaterdot", "22D7"}, {"multicloseleft", "22C9"}, {"multicloseright", "22CA"}, {"barshort", "2223"},
    {"parallelshort", "2225"}, {"integerdivide", "2216"}, {"approxorequal", "224A"}, {"followsorequal", "227F"},
    {"precedesorequal", "227E"}, {"archleftdown", "21B6"}, {"archrightdown", "21B7"}, {"Digamma", "D875DFCB"},
    {"kappa", "03BA"}, {"planckover2pi", "210F"}, {"planckover2pi1", "210F"}, {"epsiloninv", "03F6"},
    {}
};
