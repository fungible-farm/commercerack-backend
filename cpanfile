# CPAN deps for the legacy Perl backend. Derived by scanning `use|require` in lib/ + uwsgi/
# (minus in-repo namespaces + core). Most resolve from Debian apt in the Dockerfile; cpanm installs the rest.
# GUESS: version floors omitted (original pinned nothing; built on CentOS 6/7 perl 5.10-5.16).
# 🤓 AUTH, WMS, HOSTCONFIG, EBAYATTRIBS, DEFINITION::LIST are `require`d at runtime but absent from the repo => dead code paths.

requires 'DBI';
requires 'DBD::Pg';
requires 'Plack';                      # Plack::Request/Response/Builder/App::File
requires 'CGI';
requires 'CGI::PSGI';
requires 'CGI::Lite';
requires 'JSON';
requires 'JSON::XS';
requires 'JSON::Syck';
requires 'JSON::Path';
requires 'YAML';
requires 'YAML::Syck';
requires 'Try::Tiny';
requires 'Clone';
requires 'File::Slurp';
requires 'File::Copy::Recursive';
requires 'Data::GUID';
requires 'Data::UUID';
requires 'Data::Structure::Util';
requires 'Data::Merger';
requires 'Tie::Hash::Indexed';
requires 'Class::Runtime';
requires 'String::MkPasswd';
requires 'String::Urandom';
requires 'System::Command';
requires 'Text::CSV';
requires 'Text::CSV_XS';
requires 'Text::Soundex';
requires 'URI';
requires 'URI::Escape::XS';
requires 'LWP';                        # LWP::UserAgent/Simple, HTTP::* via HTTP::Message
requires 'HTTP::Cookies';
requires 'HTTP::Date';
requires 'IO::Socket::SSL';
requires 'IO::String';
requires 'IO::stringy';                # IO::Scalar
requires 'Net::DNS';
requires 'Net::FTPSSL';
requires 'MIME::Lite';
requires 'MIME::Types';
requires 'MIME::tools';                # MIME::Entity
requires 'Mail::DKIM';
requires 'Crypt::CBC';
requires 'Crypt::Twofish';
requires 'Crypt::OpenSSL::RSA';
requires 'Digest::HMAC';               # Digest::HMAC_MD5/SHA1
requires 'Digest::SHA1';
requires 'Compress::Bzip2';
requires 'Archive::Zip';
requires 'CDB_File';
requires 'Date::Calc';                 # Date::Calendar(::Profiles)
requires 'Date::Manip';
requires 'TimeDate';                   # Date::Format/Parse, Time::Zone
requires 'DateTime';
requires 'DateTime::TimeZone';
requires 'Time::Period';
requires 'HTML::Parser';               # HTML::Entities
requires 'HTML::Tree';                 # HTML::TreeBuilder
requires 'HTML::FormatText::Html2text';
requires 'CSS::Tiny';
requires 'CSS::Inliner';
requires 'CSS::Minifier::XS';
requires 'JavaScript::Minifier';
requires 'Mojolicious';                # Mojo::DOM
requires 'XML::LibXML';
requires 'XML::LibXSLT';
requires 'XML::Parser';
requires 'XML::Parser::EasyTree';
requires 'XML::SAX';
requires 'XML::SAX::Simple';
requires 'XML::Simple';
requires 'XML::Writer';
requires 'XML::RSS';
requires 'XML::Feed';
requires 'SOAP::Lite';
requires 'Image::Magick';              # apt: libimage-magick-perl (CPAN build needs matching ImageMagick)
requires 'GD::Barcode';                # ::Code39 ::QRcode
requires 'Barcode::Code128';
requires 'Business::UPC';
requires 'GIS::Distance';
requires 'Redis';
requires 'AnyEvent::Redis';
requires 'AnyEvent::HTTP';
requires 'Coro';                       # Coro::AnyEvent (uwsgi/jsonapi.pl)
requires 'Cache::Memcached';
requires 'Cache::Memcached::libmemcached';

# Third-party APIs / libs that are shut down, superseded, or unbuildable on modern perl.
# Install with: docker build --build-arg CPAN_FEATURES=legacy  (expect failures)
feature 'legacy', 'dead/superseded integrations' => sub {
    requires 'Facebook::Graph';            # Graph API v1 gone
    requires 'Net::Twitter';               # Twitter v1.1 API gone
    requires 'Lingua::EN::Keywords::Yahoo';# Yahoo Term Extraction API gone
    requires 'Captcha::reCAPTCHA';         # reCAPTCHA v1 shut down 2018
    requires 'Geo::IP';                    # legacy GeoIP DBs discontinued (GeoIP2 replaces)
    requires 'Amazon::SQS::Simple';
    requires 'Net::AWS::SES';
    requires 'Elasticsearch';              # 2014-era client; renamed Search::Elasticsearch
    requires 'ElasticSearch::QueryParser';
    requires 'JavaScript';                 # SpiderMonkey bindings
    requires 'ZMQ::LibZMQ3';
    requires 'ZMQ::Constants';
    requires 'Frontier::Client';           # XML-RPC
    requires 'Net::SFTP';
    requires 'Net::uwsgi';
    requires 'Git::Repository';
    requires 'Business::EDI';
    requires 'XML::Smart';
    requires 'Data::Dump::XML';
    requires 'HTML::WikiConverter';
    requires 'HTML::WikiConverter::Creole';
    requires 'Text::WikiCreole';
    requires 'Math::Symbolic';
};
