use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

const BCF: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<bcf:controlfile version="3.11" bltxversion="3.21">
  <bcf:datamodel>
    <bcf:entrytypes>
      <bcf:entrytype>book</bcf:entrytype>
    </bcf:entrytypes>
    <bcf:fields>
      <bcf:field fieldtype="list" datatype="name">author</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">title</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">year</bcf:field>
    </bcf:fields>
  </bcf:datamodel>
  <bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="0">
    <bcf:citekey order="1" intorder="1">tiny</bcf:citekey>
  </bcf:section>
  <bcf:sortingtemplate name="nty">
    <bcf:sort order="1">
      <bcf:sortitem order="1">title</bcf:sortitem>
    </bcf:sort>
  </bcf:sortingtemplate>
  <bcf:datalist section="0" name="nty/global//global/global/global"
    type="entry" sortingtemplatename="nty"></bcf:datalist>
</bcf:controlfile>
"#;

const BIB: &str = r#"@book{tiny,
  author = {Ada Lovelace},
  title = {Notes on the Analytical Engine},
  year = {1843}
}
"#;

const BCF_MULTI: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<bcf:controlfile version="3.11" bltxversion="3.21">
  <bcf:options component="biblatex" type="global">
    <bcf:option type="singlevalued">
      <bcf:key>sortingtemplatename</bcf:key>
      <bcf:value>none</bcf:value>
    </bcf:option>
  </bcf:options>
  <bcf:datamodel>
    <bcf:entrytypes>
      <bcf:entrytype>book</bcf:entrytype>
    </bcf:entrytypes>
    <bcf:fields>
      <bcf:field fieldtype="list" datatype="name">author</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">title</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">year</bcf:field>
    </bcf:fields>
  </bcf:datamodel>
  <bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="0">
    <bcf:citekey order="1" intorder="1">tiny</bcf:citekey>
    <bcf:citekey order="1" intorder="2">other</bcf:citekey>
  </bcf:section>
  <bcf:bibdata section="1">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="1">
    <bcf:citekey order="1" intorder="1">other</bcf:citekey>
    <bcf:citekey order="1" intorder="2">absent</bcf:citekey>
  </bcf:section>
  <bcf:sortingtemplate name="none">
    <bcf:sort order="1"><bcf:sortitem order="1">citeorder</bcf:sortitem></bcf:sort>
    <bcf:sort order="2"><bcf:sortitem order="1">intciteorder</bcf:sortitem></bcf:sort>
  </bcf:sortingtemplate>
  <bcf:datalist section="0" name="none/global//global/global/global"
    type="entry" sortingtemplatename="none"></bcf:datalist>
  <bcf:datalist section="1" name="none/global//global/global/global"
    type="entry" sortingtemplatename="none"></bcf:datalist>
</bcf:controlfile>
"#;

const BIB_MULTI: &str = r#"@book{tiny,
  author = {Ada Lovelace},
  title = {Notes on the Analytical Engine},
  year = {1843}
}
@book{other,
  author = {Grace Hopper},
  title = {Compilers},
  year = {1952}
}
"#;

const BCF_FILTERED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<bcf:controlfile version="3.11" bltxversion="3.21">
  <bcf:datamodel>
    <bcf:entrytypes>
      <bcf:entrytype>book</bcf:entrytype>
      <bcf:entrytype>article</bcf:entrytype>
    </bcf:entrytypes>
    <bcf:fields>
      <bcf:field fieldtype="list" datatype="name">author</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">title</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">year</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">shorthand</bcf:field>
      <bcf:field fieldtype="field" datatype="keyword">keywords</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">journaltitle</bcf:field>
    </bcf:fields>
  </bcf:datamodel>
  <bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="0">
    <bcf:citekey order="1" intorder="1">tiny</bcf:citekey>
    <bcf:citekey order="2" intorder="2">other</bcf:citekey>
  </bcf:section>
  <bcf:sortingtemplate name="nty">
    <bcf:sort order="1">
      <bcf:sortitem order="1">title</bcf:sortitem>
    </bcf:sort>
  </bcf:sortingtemplate>
  <bcf:datalist section="0" name="shorthand-filter" type="list" sortingtemplatename="nty">
    <bcf:filter type="field">shorthand</bcf:filter>
  </bcf:datalist>
  <bcf:datalist section="0" name="only-articles" type="list" sortingtemplatename="nty">
    <bcf:filter type="type">article</bcf:filter>
  </bcf:datalist>
  <bcf:datalist section="0" name="relevant" type="list" sortingtemplatename="nty">
    <bcf:filteror>
      <bcf:filter type="keyword">foo</bcf:filter>
      <bcf:filter type="field">shorthand</bcf:filter>
    </bcf:filteror>
  </bcf:datalist>
  <bcf:datalist section="0" name="empty-list" type="list" sortingtemplatename="nty">
    <bcf:filter type="field">doi</bcf:filter>
  </bcf:datalist>
  <bcf:datalist section="0" name="nty/global//global/global/global"
    type="entry" sortingtemplatename="nty"></bcf:datalist>
</bcf:controlfile>
"#;

const BCF_SOURCEMAP: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<bcf:controlfile version="3.11" bltxversion="3.21">
  <bcf:sourcemap>
    <bcf:maps datatype="bibtex" level="user">
      <bcf:map>
        <bcf:map_step map_field_source="journal" map_match="Journal of Tests" map_replace="J. Test."/>
        <bcf:map_step map_field_source="title" map_match="^(.+),\s*(.+)$" map_replace="$2 / $1"/>
        <bcf:map_step map_field_source="note" map_matchi="FINAL NOTES" map_replace="Edited Notes"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="author" map_match="\A([^,]+)\s*," map_final="1"/>
        <bcf:map_step map_field_set="keywords" map_field_value="$1"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="type" map_notmatch="keep" map_final="1"/>
        <bcf:map_step map_field_set="shorthand" map_field_value="Mapped"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="publisher" map_matchesi="press,other" map_replace="Press House,Other House"/>
      </bcf:map>
    </bcf:maps>
    <bcf:maps datatype="bibtex" level="driver">
      <bcf:map>
        <bcf:map_step map_field_source="journal" map_field_target="journaltitle"/>
      </bcf:map>
    </bcf:maps>
  </bcf:sourcemap>
  <bcf:datamodel>
    <bcf:entrytypes>
      <bcf:entrytype>article</bcf:entrytype>
      <bcf:entrytype>book</bcf:entrytype>
    </bcf:entrytypes>
    <bcf:fields>
      <bcf:field fieldtype="list" datatype="name">author</bcf:field>
      <bcf:field fieldtype="list" datatype="literal">publisher</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">title</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">journal</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">journaltitle</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">note</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">type</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">shorthand</bcf:field>
      <bcf:field fieldtype="field" datatype="keyword">keywords</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">year</bcf:field>
    </bcf:fields>
  </bcf:datamodel>
  <bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="0">
    <bcf:citekey order="1" intorder="1">alpha</bcf:citekey>
    <bcf:citekey order="2" intorder="2">beta</bcf:citekey>
  </bcf:section>
  <bcf:sortingtemplate name="nty">
    <bcf:sort order="1"><bcf:sortitem order="1">author</bcf:sortitem></bcf:sort>
  </bcf:sortingtemplate>
  <bcf:datalist section="0" name="nty/global//global/global/global"
    type="entry" sortingtemplatename="nty"></bcf:datalist>
</bcf:controlfile>
"#;

const BIB_SOURCEMAP: &str = r#"@article{alpha,
  author = {Author, Alice},
  title = {Alpha, A Study},
  journal = {Journal of Tests},
  note = {draft notes},
  publisher = {Press},
  type = {keep},
  year = {2000}
}
@book{beta,
  author = {Brown, Bob},
  title = {Beta Book},
  note = {final notes},
  publisher = {Other},
  type = {mapped},
  year = {2001}
}
"#;

const BCF_SOURCEMAP_ACTIONS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<bcf:controlfile version="3.11" bltxversion="3.21">
  <bcf:sourcemap>
    <bcf:maps datatype="bibtex" level="user">
      <bcf:map>
        <bcf:map_step map_field_source="title" map_match="Drop" map_final="1"/>
        <bcf:map_step map_entry_null="1"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_notfield="note" map_final="1"/>
        <bcf:map_step map_field_set="usera" map_field_value="NoNote"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="title"/>
        <bcf:map_step map_field_set="note" map_origfieldval="1"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="journal" map_field_target="journaltitle" map_final="1"/>
        <bcf:map_step map_field_set="type" map_origfield="1"/>
      </bcf:map>
      <bcf:map map_overwrite="1">
        <bcf:map_step map_field_set="note" map_field_value="[start]" map_append="1"/>
        <bcf:map_step map_field_source="title"/>
        <bcf:map_step map_field_set="note" map_origfieldval="1" map_append="1"/>
        <bcf:map_step map_field_set="note" map_field_value="[end]" map_appendstrict="1"/>
      </bcf:map>
      <bcf:map>
        <bcf:per_type>article</bcf:per_type>
        <bcf:map_step map_field_set="keywords" map_field_value="article-mapped"/>
      </bcf:map>
      <bcf:map>
        <bcf:per_nottype>article</bcf:per_nottype>
        <bcf:map_step map_field_set="shorthand" map_field_value="notarticle"/>
      </bcf:map>
      <bcf:map map_overwrite="1" map_foreach="title,note">
        <bcf:map_step map_field_source="$MAPLOOP" map_match="Alpha" map_replace="OMEGA"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_entrykey_cited="1" map_final="1"/>
        <bcf:map_step map_field_set="abstract" map_field_value="Cited"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_entrykey_nocited="1" map_final="1"/>
        <bcf:map_step map_field_set="abstract" map_field_value="Nocited"/>
      </bcf:map>
    </bcf:maps>
  </bcf:sourcemap>
  <bcf:datamodel>
    <bcf:entrytypes>
      <bcf:entrytype>article</bcf:entrytype>
      <bcf:entrytype>book</bcf:entrytype>
    </bcf:entrytypes>
    <bcf:fields>
      <bcf:field fieldtype="list" datatype="name">author</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">title</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">note</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">journal</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">journaltitle</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">type</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">shorthand</bcf:field>
      <bcf:field fieldtype="field" datatype="keyword">keywords</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">abstract</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">usera</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">year</bcf:field>
    </bcf:fields>
  </bcf:datamodel>
  <bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="0">
    <bcf:citekey order="1" intorder="1">a</bcf:citekey>
    <bcf:citekey order="2" intorder="2" nocite="1">b</bcf:citekey>
    <bcf:citekey order="3" intorder="3">c</bcf:citekey>
  </bcf:section>
  <bcf:sortingtemplate name="nty">
    <bcf:sort order="1"><bcf:sortitem order="1">author</bcf:sortitem></bcf:sort>
  </bcf:sortingtemplate>
  <bcf:datalist section="0" name="nty/global//global/global/global"
    type="entry" sortingtemplatename="nty"></bcf:datalist>
</bcf:controlfile>
"#;

const BIB_SOURCEMAP_ACTIONS: &str = r#"@article{a,
  author = {Author, Alice},
  title = {Alpha Study},
  journal = {Journal of Tests},
  note = {Original},
  year = {2000}
}
@book{b,
  author = {Brown, Bob},
  title = {Beta Book},
  year = {2001}
}
@book{c,
  author = {Clark, Carol},
  title = {Drop Me},
  year = {2002}
}
"#;

const BCF_SOURCEMAP_ENTRIES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<bcf:controlfile version="3.11" bltxversion="3.21">
  <bcf:sourcemap>
    <bcf:maps datatype="bibtex" level="user">
      <bcf:map>
        <bcf:map_step map_field_source="title" map_match="Alpha" map_final="1"/>
        <bcf:map_step map_entry_new="created" map_entry_newtype="misc" map_entry_nocite="1"/>
        <bcf:map_step map_entrytarget="created" map_field_set="title" map_field_value="Created Entry"/>
        <bcf:map_step map_entrytarget="created" map_field_set="author" map_field_value="Zeta, Zoe"/>
        <bcf:map_step map_entrytarget="created" map_field_set="year" map_field_value="1999"/>
      </bcf:map>
      <bcf:map map_overwrite="1">
        <bcf:map_step map_field_source="title" map_match="^Alpha (.*)$" map_final="1"/>
        <bcf:map_step map_entry_clone="clone-$1" map_entry_nocite="1"/>
        <bcf:map_step map_entrytarget="clone-$1" map_field_set="title" map_field_value="Cloned $1"/>
        <bcf:map_step map_entrytarget="clone-$1" map_field_set="author" map_field_value="Clone, Clara"/>
        <bcf:map_step map_entrytarget="clone-$1" map_field_set="year" map_field_value="2001"/>
        <bcf:map_step map_entrytarget="clone-$1" map_field_set="note" map_field_value="Clone Note"/>
      </bcf:map>
      <bcf:map map_foreach="tags">
        <bcf:map_step map_field_source="tags" map_match="." map_final="1"/>
        <bcf:map_step map_entry_new="made-$MAPLOOP-$MAPUNIQ" map_entry_newtype="misc" map_entry_nocite="1"/>
        <bcf:map_step map_entrytarget="made-$MAPLOOP-$MAPUNIQVAL" map_field_set="title" map_field_value="Made $MAPLOOP"/>
        <bcf:map_step map_entrytarget="made-$MAPLOOP-$MAPUNIQVAL" map_field_set="note" map_field_value="loop-$MAPLOOP"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="title" map_match="Alpha" map_final="1"/>
        <bcf:map_step map_entry_new="cited-new" map_entry_newtype="misc"/>
        <bcf:map_step map_entrytarget="cited-new" map_field_set="title" map_field_value="Cited New"/>
        <bcf:map_step map_entrytarget="cited-new" map_field_set="year" map_field_value="1998"/>
      </bcf:map>
    </bcf:maps>
  </bcf:sourcemap>
  <bcf:datamodel>
    <bcf:entrytypes>
      <bcf:entrytype>article</bcf:entrytype>
      <bcf:entrytype>book</bcf:entrytype>
      <bcf:entrytype>misc</bcf:entrytype>
    </bcf:entrytypes>
    <bcf:fields>
      <bcf:field fieldtype="list" datatype="name">author</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">title</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">journaltitle</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">note</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">year</bcf:field>
    </bcf:fields>
  </bcf:datamodel>
  <bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="0">
    <bcf:citekey order="1" intorder="1">alpha</bcf:citekey>
    <bcf:citekey order="1" intorder="2">beta</bcf:citekey>
    <bcf:citekey order="2" intorder="1">cited-new</bcf:citekey>
  </bcf:section>
  <bcf:sortingtemplate name="nty">
    <bcf:sort order="1">
      <bcf:sortitem order="1">author</bcf:sortitem>
      <bcf:sortitem order="2">title</bcf:sortitem>
    </bcf:sort>
  </bcf:sortingtemplate>
  <bcf:datalist section="0" name="nty/global//global/global/global"
    type="entry" sortingtemplatename="nty"></bcf:datalist>
</bcf:controlfile>
"#;

const BIB_SOURCEMAP_ENTRIES: &str = r#"@article{alpha,
  author = {Author, Alice},
  title = {Alpha Study},
  journaltitle = {Journal of Tests},
  year = {2000},
  tags = {one,two}
}
@book{beta,
  author = {Brown, Bob},
  title = {Beta Book},
  year = {2001}
}
"#;

const BIB_FILTERED: &str = r#"@book{tiny,
  author = {Ada Lovelace},
  title = {Notes on the Analytical Engine},
  year = {1843},
  shorthand = {Notes},
  keywords = {foo, bar}
}
@article{other,
  author = {Grace Hopper},
  title = {Compilers},
  journaltitle = {Computing},
  year = {1952},
  keywords = {foo}
}
"#;

const BCF_XDATA: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<bcf:controlfile version="3.11" bltxversion="3.21">
  <bcf:sourcemap>
    <bcf:maps datatype="bibtex" level="driver">
      <bcf:map>
        <bcf:map_step map_field_source="journal" map_field_target="journaltitle"/>
      </bcf:map>
    </bcf:maps>
  </bcf:sourcemap>
  <bcf:datamodel>
    <bcf:entrytypes>
      <bcf:entrytype>book</bcf:entrytype>
      <bcf:entrytype skip_output="true">xdata</bcf:entrytype>
    </bcf:entrytypes>
    <bcf:fields>
      <bcf:field fieldtype="list" datatype="name">author</bcf:field>
      <bcf:field fieldtype="list" datatype="literal">publisher</bcf:field>
      <bcf:field fieldtype="list" datatype="literal">location</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">title</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">journal</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">journaltitle</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">note</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">year</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">month</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">day</bcf:field>
      <bcf:field fieldtype="field" datatype="date">date</bcf:field>
      <bcf:field fieldtype="field" datatype="range">pages</bcf:field>
      <bcf:field fieldtype="field" datatype="uri">url</bcf:field>
      <bcf:field fieldtype="field" format="xsv" datatype="keyword">keywords</bcf:field>
      <bcf:field fieldtype="field" format="xsv" datatype="entrykey" skip_output="true">xdata</bcf:field>
    </bcf:fields>
  </bcf:datamodel>
  <bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="0">
    <bcf:citekey order="1" intorder="1">child</bcf:citekey>
    <bcf:citekey order="2" intorder="2">gran</bcf:citekey>
    <bcf:citekey order="3" intorder="3">other</bcf:citekey>
    <bcf:citekey order="4" intorder="4">extra</bcf:citekey>
  </bcf:section>
  <bcf:sortingtemplate name="nty">
    <bcf:sort order="1"><bcf:sortitem order="1">author</bcf:sortitem></bcf:sort>
  </bcf:sortingtemplate>
  <bcf:datalist section="0" name="nty/global//global/global/global"
    type="entry" sortingtemplatename="nty"></bcf:datalist>
</bcf:controlfile>
"#;

const BIB_XDATA: &str = r#"@xdata{base,
  publisher = {Base Press and Other Press},
  location = {Base City},
  date = {2001-02-03},
  url = {https://example.com/base},
  pages = {10--20},
  keywords = {alpha, beta}
}
@xdata{extra,
  xdata = {base},
  author = {Ada Lovelace and Grace Hopper},
  publisher = {Shared Press},
  journal = {Journal of Tests},
  note = {Shared Note},
  title = {Shared Title}
}
@xdata{shared,
  author = {Placeholder One and Zoe Zebra},
  publisher = {Zed Press},
  title = {Gran Title},
  note = {Gran Note}
}
@book{child,
  xdata = {extra},
  title = {Child Book},
  location = {Child City},
  year = {2024}
}
@book{gran,
  author = {xdata=shared-author-2},
  publisher = {xdata=shared-publisher},
  title = {xdata=shared-title},
  note = {xdata=shared-note},
  year = {2020}
}
@book{other,
  author = {Alan Turing},
  title = {Other Book},
  publisher = {Own Press},
  year = {1952}
}
"#;

const BCF_REGEX_PERL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<bcf:controlfile version="3.11" bltxversion="3.21">
  <bcf:sourcemap>
    <bcf:maps datatype="bibtex" level="user">
      <bcf:map>
        <bcf:map_step map_field_source="title" map_match="(?&lt;=The\s)(\w+)" map_replace="L($1)"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="note" map_match="The\s+(?=Quick\s+(\w+))(\w+)\s+(\w+)" map_replace="Look $3-$2-$1"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="title" map_match="(?i)inline" map_replace="Scoped"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="note" map_match="(?i:foo)\s+(\w+)\s+\1" map_replace="REPEAT($1)"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="note" map_match="\A(?'word'\w+)\s+\k'word'" map_replace="DUP($1)"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="note" map_match="(?&lt;!Bad\s)note" map_replace="NOTE"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="abstract" map_match="\A(?!Bad\b)(.+)$" map_replace="OK: $1"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="note" map_match="\Qfoo\E" map_replace="QUOTED"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="publisher" map_match="\p{Lu}\p{Ll}+" map_replace="Word"/>
      </bcf:map>
      <bcf:map>
        <bcf:map_step map_field_source="titleaddon" map_match="\P{L}+" map_replace="X"/>
      </bcf:map>
    </bcf:maps>
  </bcf:sourcemap>
  <bcf:datamodel>
    <bcf:entrytypes>
      <bcf:entrytype>article</bcf:entrytype>
      <bcf:entrytype>book</bcf:entrytype>
      <bcf:entrytype>misc</bcf:entrytype>
    </bcf:entrytypes>
    <bcf:fields>
      <bcf:field fieldtype="list" datatype="name">author</bcf:field>
      <bcf:field fieldtype="list" datatype="literal">publisher</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">title</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">note</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">abstract</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">titleaddon</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">year</bcf:field>
    </bcf:fields>
  </bcf:datamodel>
  <bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="0">
    <bcf:citekey order="1" intorder="1">look</bcf:citekey>
    <bcf:citekey order="2" intorder="2">inline</bcf:citekey>
    <bcf:citekey order="3" intorder="3">named</bcf:citekey>
    <bcf:citekey order="4" intorder="4">negative</bcf:citekey>
    <bcf:citekey order="5" intorder="5">positive</bcf:citekey>
    <bcf:citekey order="6" intorder="6">plain</bcf:citekey>
    <bcf:citekey order="7" intorder="7">property</bcf:citekey>
    <bcf:citekey order="8" intorder="8">literal</bcf:citekey>
  </bcf:section>
  <bcf:sortingtemplate name="nty">
    <bcf:sort order="1"><bcf:sortitem order="1">author</bcf:sortitem></bcf:sort>
  </bcf:sortingtemplate>
  <bcf:datalist section="0" name="nty/global//global/global/global"
    type="entry" sortingtemplatename="nty"></bcf:datalist>
</bcf:controlfile>
"#;

const BIB_REGEX_PERL: &str = r#"@book{look,
  author = {Alpha, Ann},
  title = {The Quick Brown},
  note = {The Quick Brown},
  year = {2000}
}
@article{inline,
  author = {Beta, Bob},
  title = {Inline Case Study},
  note = {FOO Baz Baz},
  year = {2001}
}
@misc{named,
  author = {Clark, Carol},
  title = {Named Groups},
  note = {echo echo rest},
  year = {2002}
}
@misc{negative,
  author = {Davis, Dan},
  title = {Negative Lookahead},
  note = {Bad note},
  abstract = {Bad abstract},
  year = {2003}
}
@misc{positive,
  author = {Evans, Eve},
  title = {Positive Lookahead},
  note = {Good note},
  abstract = {Good abstract},
  year = {2004}
}
@misc{plain,
  author = {Foster, Fran},
  title = {Plain Note},
  note = {plain note},
  year = {2005}
}
@book{property,
  author = {Green, Gina},
  title = {Unicode Properties},
  publisher = {Alpha Beta},
  titleaddon = {12abc34},
  note = {QfooE},
  year = {2006}
}
@misc{literal,
  author = {Hill, Hank},
  title = {Literal Quote},
  note = {foo},
  year = {2007}
}
"#;

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl Project {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "latech-biblatex-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let project = Self(path);
        project.write("main.bcf", BCF);
        project.write("refs.bib", BIB);
        project
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_latech"));
        command
            .current_dir(&self.0)
            .env_remove("LATECH_TEXLIVE_ROOT")
            .env_remove("LATECH_TIMINGS")
            .env_remove("LATECH_BUILD_CACHE")
            .env("PATH", "")
            .env("LATECH_CACHE_DIR", self.0.join("cache"));
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn tex_document(&self) {
        let _ = fs::remove_file(self.0.join("main.bcf"));
        let mut lines = String::from("\\immediate\\openout1=main.bcf\n");
        for line in BCF.lines() {
            lines.push_str(&format!("\\immediate\\write1{{{line}}}\n"));
        }
        lines.push_str(
            "\\immediate\\closeout1\n\
             \\openin3=main.aux\n\
             \\ifeof3\n\
             \\immediate\\openout3=main.aux\n\
             \\immediate\\write3{seen}\n\
             \\immediate\\closeout3\n\
             \\else\n\
             \\closein3\n\
             \\openin2=main.bbl\n\
             \\ifeof2\n\
             \\errmessage{missing staged BBL}\n\
             \\else\n\
             \\closein2\n\
             \\fi\n\
             \\fi\n\
             \\shipout\\hbox{\\vrule width 1pt height 4pt}\n\
             \\end\n",
        );
        self.write("main.tex", &lines);
        self.write("init.tex", "\\catcode123=1 \\catcode125=2 \\dump");
        let output = self.run(&["make-format", "init.tex", "-o", "init.ltf"]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn biber_cli_writes_bbl_and_log_and_reports_errors() {
    let project = Project::new();
    let output = project.run(&["biber", "main.bcf"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("Reading 'main.bcf'"), "{stdout}");
    let bbl = fs::read_to_string(project.0.join("main.bbl")).unwrap();
    assert!(bbl.contains("\\entry{tiny}{book}{}{}"));
    assert!(bbl.contains("family={Lovelace}"));
    assert!(bbl.contains("given={Ada}"));
    assert!(bbl.contains("\\field{title}{Notes on the Analytical Engine}"));
    assert!(bbl.contains("\\field{year}{1843}"));
    let blg = fs::read_to_string(project.0.join("main.blg")).unwrap();
    assert!(blg.contains("Writing 'main.bbl' with encoding 'UTF-8'"));
    assert!(blg.contains("Found BibTeX data source 'refs.bib'"));

    fs::remove_file(project.0.join("refs.bib")).unwrap();
    fs::remove_file(project.0.join("main.bbl")).unwrap();
    let missing = project.run(&["biber", "main.bcf"]);
    assert!(!missing.status.success());
    assert!(!project.0.join("main.bbl").exists());

    project.write("main.bcf", "<bcf:controlfile>");
    let broken = project.run(&["biber", "main.bcf"]);
    assert!(!broken.status.success());
    assert!(!project.0.join("main.bbl").exists());
}

#[test]
fn biber_cli_writes_multiple_refsections_deterministically() {
    let project = Project::new();
    project.write("main.bcf", BCF_MULTI);
    project.write("refs.bib", BIB_MULTI);
    let first = project.run(&["biber", "main.bcf"]);
    let stdout = String::from_utf8_lossy(&first.stdout);
    let stderr = String::from_utf8_lossy(&first.stderr);
    assert!(first.status.success(), "{stdout}\n{stderr}");
    assert!(stderr.contains("absent"), "{stderr}");
    let bbl = fs::read_to_string(project.0.join("main.bbl")).unwrap();
    let blg = fs::read_to_string(project.0.join("main.blg")).unwrap();
    let section0_start = bbl.find("\\refsection{0}\n").unwrap();
    let section1_start = bbl.find("\\refsection{1}\n").unwrap();
    assert!(section0_start < section1_start);
    let section0 = &bbl[section0_start..section1_start];
    let section1 = &bbl[section1_start..];
    assert!(
        section0.find("\\entry{tiny}{book}").unwrap()
            < section0.find("\\entry{other}{book}").unwrap()
    );
    assert!(section1.contains("\\entry{other}{book}"));
    assert!(section1.contains("\\missing{absent}"));
    assert!(blg.contains("Found 2 citekeys in bib section 0"));
    assert!(blg.contains("Found 2 citekeys in bib section 1"));
    assert!(blg.contains("Processing section 1"));
    assert!(blg.contains("WARN - I didn't find a database entry for 'absent' (section 1)"));

    let second = project.run(&["biber", "main.bcf"]);
    assert!(second.status.success());
    assert_eq!(
        fs::read(project.0.join("main.bbl")).unwrap(),
        bbl.as_bytes()
    );
    assert_eq!(
        fs::read(project.0.join("main.blg")).unwrap(),
        blg.as_bytes()
    );
}

#[test]
fn biber_cli_applies_datalist_filters_and_emits_keywords() {
    let project = Project::new();
    project.write("main.bcf", BCF_FILTERED);
    project.write("refs.bib", BIB_FILTERED);
    let first = project.run(&["biber", "main.bcf"]);
    let stdout = String::from_utf8_lossy(&first.stdout);
    let stderr = String::from_utf8_lossy(&first.stderr);
    assert!(first.status.success(), "{stdout}\n{stderr}");
    let bbl = fs::read_to_string(project.0.join("main.bbl")).unwrap();
    let list_block = |name: &str| {
        let marker = format!("\\datalist[list]{{{name}}}\n");
        let start = bbl
            .find(&marker)
            .unwrap_or_else(|| panic!("missing {name}"));
        let rest = &bbl[start..];
        let end = rest.find("\\enddatalist").unwrap();
        rest[..end].to_owned()
    };
    let shorthand = list_block("shorthand-filter");
    assert!(shorthand.contains("\\entry{tiny}{book}"), "{shorthand}");
    assert!(!shorthand.contains("\\entry{other}"), "{shorthand}");
    let articles = list_block("only-articles");
    assert!(articles.contains("\\entry{other}{article}"), "{articles}");
    assert!(!articles.contains("\\entry{tiny}"), "{articles}");
    let relevant = list_block("relevant");
    assert!(relevant.contains("\\entry{tiny}{book}"), "{relevant}");
    assert!(relevant.contains("\\entry{other}{article}"), "{relevant}");
    assert!(!bbl.contains("empty-list"), "{bbl}");
    assert!(bbl.contains("\\keyw{foo,bar}"), "{bbl}");
    assert!(bbl.contains("\\keyw{foo}"), "{bbl}");
    assert!(!bbl.contains("\\field{keywords}"), "{bbl}");
    let global_start = bbl.find("\\datalist[entry]").unwrap();
    let global = &bbl[global_start..];
    assert!(global.contains("\\entry{tiny}{book}"), "{global}");
    assert!(global.contains("\\entry{other}{article}"), "{global}");
    assert!(global.contains("\\keyw{foo,bar}"), "{global}");

    let second = project.run(&["biber", "main.bcf"]);
    assert!(second.status.success());
    assert_eq!(
        fs::read(project.0.join("main.bbl")).unwrap(),
        bbl.as_bytes()
    );
    let blg = fs::read(project.0.join("main.blg")).unwrap();
    let log = String::from_utf8_lossy(&blg);
    assert!(log.contains("Sorting list 'shorthand-filter' of type 'list'"));
    assert!(log.contains("Sorting list 'empty-list' of type 'list'"));
}

#[test]
fn biber_cli_applies_source_map_expressions() {
    let project = Project::new();
    project.write("main.bcf", BCF_SOURCEMAP);
    project.write("refs.bib", BIB_SOURCEMAP);
    let first = project.run(&["biber", "main.bcf"]);
    let stdout = String::from_utf8_lossy(&first.stdout);
    let stderr = String::from_utf8_lossy(&first.stderr);
    assert!(first.status.success(), "{stdout}\n{stderr}");
    let bbl = fs::read_to_string(project.0.join("main.bbl")).unwrap();
    let alpha = &bbl[bbl.find("\\entry{alpha}").unwrap()..bbl.find("\\entry{beta}").unwrap()];
    assert!(alpha.contains("\\field{journaltitle}{J. Test.}"), "{alpha}");
    assert!(alpha.contains("\\field{note}{draft notes}"), "{alpha}");
    assert!(alpha.contains("\\field{title}{A Study / Alpha}"), "{alpha}");
    assert!(
        alpha.contains("\\list{publisher}{1}{%\n        {Press House}%"),
        "{alpha}"
    );
    assert!(alpha.contains("\\keyw{Author}"), "{alpha}");
    assert!(!alpha.contains("\\field{shorthand}"), "{alpha}");
    let beta = &bbl[bbl.find("\\entry{beta}").unwrap()..];
    assert!(beta.contains("\\field{note}{Edited Notes}"), "{beta}");
    assert!(beta.contains("\\field{shorthand}{Mapped}"), "{beta}");
    assert!(
        beta.contains("\\list{publisher}{1}{%\n        {Other House}%"),
        "{beta}"
    );
    assert!(beta.contains("\\keyw{Brown}"), "{beta}");

    let second = project.run(&["biber", "main.bcf"]);
    assert!(second.status.success());
    assert_eq!(
        fs::read(project.0.join("main.bbl")).unwrap(),
        bbl.as_bytes()
    );
}

#[test]
fn biber_cli_applies_source_map_actions_conditions_and_foreach() {
    let project = Project::new();
    project.write("main.bcf", BCF_SOURCEMAP_ACTIONS);
    project.write("refs.bib", BIB_SOURCEMAP_ACTIONS);
    let first = project.run(&["biber", "main.bcf"]);
    let stdout = String::from_utf8_lossy(&first.stdout);
    let stderr = String::from_utf8_lossy(&first.stderr);
    assert!(first.status.success(), "{stdout}\n{stderr}");
    assert!(
        stderr.contains("Entry with key 'c' in section '0' is cited and found but not created"),
        "{stderr}"
    );
    let bbl = fs::read_to_string(project.0.join("main.bbl")).unwrap();
    let a = &bbl[bbl.find("\\entry{a}").unwrap()..bbl.find("\\entry{b}").unwrap()];
    let b = &bbl[bbl.find("\\entry{b}").unwrap()..];
    assert!(a.contains("\\entry{a}{article}{}{}"), "{a}");
    assert!(a.contains("\\field{journaltitle}{Journal of Tests}"), "{a}");
    assert!(a.contains("\\field{type}{journal}"), "{a}");
    assert!(
        a.contains("\\field{note}{Original[start]OMEGA Study[end]}"),
        "{a}"
    );
    assert!(a.contains("\\field{title}{OMEGA Study}"), "{a}");
    assert!(a.contains("\\keyw{article-mapped}"), "{a}");
    assert!(a.contains("\\field{abstract}{Cited}"), "{a}");
    assert!(!a.contains("\\field{usera}"), "{a}");
    assert!(b.contains("\\entry{b}{book}{}{}"), "{b}");
    assert!(b.contains("\\field{usera}{NoNote}"), "{b}");
    assert!(
        b.contains("\\field{note}{Beta Book[start]Beta Book[end]}"),
        "{b}"
    );
    assert!(b.contains("\\field{shorthand}{notarticle}"), "{b}");
    assert!(b.contains("\\field{abstract}{Nocited}"), "{b}");
    assert!(!b.contains("\\keyw{"), "{b}");
    assert!(!bbl.contains("\\entry{c}"), "{bbl}");
    assert!(!bbl.contains("\\missing{c}"), "{bbl}");

    let second = project.run(&["biber", "main.bcf"]);
    assert!(second.status.success());
    assert_eq!(
        fs::read(project.0.join("main.bbl")).unwrap(),
        bbl.as_bytes()
    );
}

#[test]
fn biber_cli_applies_source_map_entry_creation_and_mapuniq() {
    let project = Project::new();
    project.write("main.bcf", BCF_SOURCEMAP_ENTRIES);
    project.write("refs.bib", BIB_SOURCEMAP_ENTRIES);
    let first = project.run(&["biber", "main.bcf"]);
    let stdout = String::from_utf8_lossy(&first.stdout);
    let stderr = String::from_utf8_lossy(&first.stderr);
    assert!(first.status.success(), "{stdout}\n{stderr}");
    assert!(stderr.is_empty(), "{stderr}");
    let bbl = fs::read_to_string(project.0.join("main.bbl")).unwrap();
    let blg = fs::read_to_string(project.0.join("main.blg")).unwrap();
    let block = |key: &str| {
        let marker = format!("\\entry{{{key}}}");
        let start = bbl
            .find(&marker)
            .unwrap_or_else(|| panic!("missing entry {key}: {bbl}"));
        let rest = &bbl[start..];
        let end = rest[marker.len()..]
            .find("\\entry{")
            .map(|offset| marker.len() + offset)
            .unwrap_or(rest.len());
        &rest[..end]
    };
    let created = block("created");
    assert!(
        created.starts_with("\\entry{created}{misc}{}{}"),
        "{created}"
    );
    assert!(
        created.contains("\\field{title}{Created Entry}"),
        "{created}"
    );
    assert!(created.contains("family={Zeta}"), "{created}");
    assert!(created.contains("\\true{nocite}"), "{created}");
    let clone = block("clone-Study");
    assert!(
        clone.starts_with("\\entry{clone-Study}{article}{}{}"),
        "{clone}"
    );
    assert!(clone.contains("\\field{title}{Cloned Study}"), "{clone}");
    assert!(clone.contains("\\field{note}{Clone Note}"), "{clone}");
    assert!(clone.contains("family={Clone}"), "{clone}");
    assert!(clone.contains("\\true{nocite}"), "{clone}");
    let made_one = block("made-one-ltmap00000001");
    assert!(made_one.contains("\\field{title}{Made one}"), "{made_one}");
    assert!(made_one.contains("\\field{note}{loop-one}"), "{made_one}");
    assert!(made_one.contains("\\true{nocite}"), "{made_one}");
    let made_two = block("made-two-ltmap00000002");
    assert!(made_two.contains("\\field{title}{Made two}"), "{made_two}");
    assert!(made_two.contains("\\field{note}{loop-two}"), "{made_two}");
    let cited_new = block("cited-new");
    assert!(
        cited_new.contains("\\field{title}{Cited New}"),
        "{cited_new}"
    );
    assert!(cited_new.contains("\\field{year}{1998}"), "{cited_new}");
    assert!(!cited_new.contains("\\true{nocite}"), "{cited_new}");
    assert!(!bbl.contains("\\missing{cited-new}"), "{bbl}");
    assert!(!blg.contains("WARN -"), "{blg}");

    let second = project.run(&["biber", "main.bcf"]);
    assert!(second.status.success());
    assert_eq!(
        fs::read(project.0.join("main.bbl")).unwrap(),
        bbl.as_bytes()
    );
    assert_eq!(
        fs::read(project.0.join("main.blg")).unwrap(),
        blg.as_bytes()
    );
}

#[test]
fn biber_cli_applies_xdata_inheritance() {
    let project = Project::new();
    project.write("main.bcf", BCF_XDATA);
    project.write("refs.bib", BIB_XDATA);
    let first = project.run(&["biber", "main.bcf"]);
    let stdout = String::from_utf8_lossy(&first.stdout);
    let stderr = String::from_utf8_lossy(&first.stderr);
    assert!(first.status.success(), "{stdout}\n{stderr}");
    assert!(stderr.is_empty(), "{stderr}");
    let bbl = fs::read_to_string(project.0.join("main.bbl")).unwrap();
    assert!(!bbl.contains("\\entry{extra}{xdata}"), "{bbl}");
    assert!(!bbl.contains("\\entry{base}{xdata}"), "{bbl}");
    assert!(!bbl.contains("\\field{xdata}"), "{bbl}");
    let block = |key: &str| {
        let marker = format!("\\entry{{{key}}}");
        let start = bbl
            .find(&marker)
            .unwrap_or_else(|| panic!("missing entry {key}: {bbl}"));
        let rest = &bbl[start..];
        let end = rest[marker.len()..]
            .find("\n    \\entry{")
            .map(|offset| marker.len() + offset + 1)
            .unwrap_or(rest.len());
        &rest[..end]
    };
    let child = block("child");
    assert!(child.contains("\\name{author}{2}{}{%"), "{child}");
    assert!(child.contains("family={Lovelace}"), "{child}");
    assert!(child.contains("family={Hopper}"), "{child}");
    assert!(child.contains("\\list{publisher}{2}{%"), "{child}");
    assert!(child.contains("{Base Press}%"), "{child}");
    assert!(child.contains("{Other Press}%"), "{child}");
    assert!(
        child.contains("\\list{location}{1}{%\n        {Base City}%"),
        "{child}"
    );
    assert!(child.contains("\\field{note}{Shared Note}"), "{child}");
    assert!(child.contains("\\field{title}{Shared Title}"), "{child}");
    assert!(
        child.contains("\\field{journaltitle}{Journal of Tests}"),
        "{child}"
    );
    assert!(child.contains("\\field{day}{3}"), "{child}");
    assert!(child.contains("\\field{month}{2}"), "{child}");
    assert!(child.contains("\\field{year}{2001}"), "{child}");
    assert!(!child.contains("\\field{dateera}"), "{child}");
    assert!(child.contains("\\range{pages}{11}"), "{child}");
    assert!(child.contains("\\verb https://example.com/base"), "{child}");
    assert!(child.contains("\\keyw{alpha,beta}"), "{child}");
    let gran = block("gran");
    assert!(gran.contains("\\name{author}{1}{}{%"), "{gran}");
    assert!(gran.contains("family={Zebra}"), "{gran}");
    assert!(!gran.contains("family={Placeholder}"), "{gran}");
    assert!(
        gran.contains("\\list{publisher}{1}{%\n        {Zed Press}%"),
        "{gran}"
    );
    assert!(gran.contains("\\field{title}{Gran Title}"), "{gran}");
    assert!(gran.contains("\\field{note}{Gran Note}"), "{gran}");
    let blg = fs::read_to_string(project.0.join("main.blg")).unwrap();
    assert!(!blg.contains("WARN -"), "{blg}");

    let second = project.run(&["biber", "main.bcf"]);
    assert!(second.status.success());
    assert_eq!(
        fs::read(project.0.join("main.bbl")).unwrap(),
        bbl.as_bytes()
    );
    assert_eq!(
        fs::read(project.0.join("main.blg")).unwrap(),
        blg.as_bytes()
    );
}

#[test]
fn biber_cli_applies_perl_regex_source_map_features() {
    let project = Project::new();
    project.write("main.bcf", BCF_REGEX_PERL);
    project.write("refs.bib", BIB_REGEX_PERL);
    let first = project.run(&["biber", "main.bcf"]);
    let stdout = String::from_utf8_lossy(&first.stdout);
    let stderr = String::from_utf8_lossy(&first.stderr);
    assert!(first.status.success(), "{stdout}\n{stderr}");
    assert!(stderr.is_empty(), "{stderr}");
    let bbl = fs::read_to_string(project.0.join("main.bbl")).unwrap();
    let block = |key: &str| {
        let marker = format!("\\entry{{{key}}}");
        let start = bbl
            .find(&marker)
            .unwrap_or_else(|| panic!("missing entry {key}: {bbl}"));
        let rest = &bbl[start..];
        let end = rest[marker.len()..]
            .find("\n    \\entry{")
            .map(|offset| marker.len() + offset + 1)
            .unwrap_or(rest.len());
        &rest[..end]
    };
    let look = block("look");
    assert!(
        look.contains("\\field{title}{The L(Quick) Brown}"),
        "{look}"
    );
    assert!(
        look.contains("\\field{note}{Look Brown-Quick-Brown}"),
        "{look}"
    );
    let inline = block("inline");
    assert!(
        inline.contains("\\field{title}{Scoped Case Study}"),
        "{inline}"
    );
    assert!(inline.contains("\\field{note}{REPEAT(Baz)}"), "{inline}");
    let named = block("named");
    assert!(named.contains("\\field{note}{DUP(echo) rest}"), "{named}");
    let negative = block("negative");
    assert!(
        negative.contains("\\field{abstract}{Bad abstract}"),
        "{negative}"
    );
    assert!(negative.contains("\\field{note}{Bad note}"), "{negative}");
    let positive = block("positive");
    assert!(
        positive.contains("\\field{abstract}{OK: Good abstract}"),
        "{positive}"
    );
    assert!(positive.contains("\\field{note}{Good NOTE}"), "{positive}");
    let plain = block("plain");
    assert!(plain.contains("\\field{note}{plain NOTE}"), "{plain}");
    let property = block("property");
    assert!(
        property.contains("\\list{publisher}{1}{%\n        {Word Word}%"),
        "{property}"
    );
    assert!(property.contains("\\field{note}{QUOTED}"), "{property}");
    assert!(
        property.contains("\\field{titleaddon}{XabcX}"),
        "{property}"
    );
    let literal = block("literal");
    assert!(literal.contains("\\field{note}{foo}"), "{literal}");
    let blg = fs::read_to_string(project.0.join("main.blg")).unwrap();
    assert!(!blg.contains("WARN -"), "{blg}");

    let second = project.run(&["biber", "main.bcf"]);
    assert!(second.status.success());
    assert_eq!(
        fs::read(project.0.join("main.bbl")).unwrap(),
        bbl.as_bytes()
    );
    assert_eq!(
        fs::read(project.0.join("main.blg")).unwrap(),
        blg.as_bytes()
    );
}

#[test]
fn build_and_source_pdf_run_staged_biber() {
    let project = Project::new();
    project.tex_document();
    let output = project.run(&["build", "main.tex", "--format", "init.ltf", "-o", "out.pdf"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.contains("Running Biber in memory for main.bcf."),
        "{stderr}"
    );
    assert!(project.0.join("out.pdf").is_file());
    assert!(!project.0.join("main.bcf").exists());
    assert!(!project.0.join("main.bbl").exists());
    assert!(!project.0.join("main.blg").exists());

    let explicit = project.run(&[
        "build",
        "main.tex",
        "--format",
        "init.ltf",
        "--biber",
        "-o",
        "explicit.pdf",
    ]);
    let stderr = String::from_utf8_lossy(&explicit.stderr);
    assert!(explicit.status.success(), "{stderr}");
    assert!(project.0.join("explicit.pdf").is_file());
    let bbl = fs::read_to_string(project.0.join("main.bbl")).unwrap();
    assert!(bbl.contains("\\entry{tiny}{book}{}{}"));
    assert!(project.0.join("main.blg").is_file());

    fs::remove_file(project.0.join("main.bbl")).unwrap();
    fs::remove_file(project.0.join("main.blg")).unwrap();
    let source = project.run(&[
        "source-pdf",
        "main.tex",
        "--format",
        "init.ltf",
        "--managed-output",
        "main.aux",
        "--managed-output",
        "main.bcf",
        "--biber",
        "-o",
        "source.pdf",
    ]);
    let stdout = String::from_utf8_lossy(&source.stdout);
    let stderr = String::from_utf8_lossy(&source.stderr);
    assert!(source.status.success(), "{stdout}\n{stderr}");
    assert!(project.0.join("source.pdf").is_file());
    let bbl = fs::read_to_string(project.0.join("main.bbl")).unwrap();
    assert!(bbl.contains("\\entry{tiny}{book}{}{}"));
    assert!(project.0.join("main.blg").is_file());
}
