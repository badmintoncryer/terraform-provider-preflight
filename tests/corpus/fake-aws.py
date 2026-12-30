"""Answers the few AWS calls that terraform plan makes on the examples, so that no real AWS is needed. fake-aws.py [port]"""
import sys
import http.server,urllib.parse,json,re
def x(b): return 200,'text/xml',b
class H(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s): s.do_POST()
    def do_POST(s):
        n=int(s.headers.get('content-length') or 0); b=s.rfile.read(n).decode('utf8','replace')
        q=dict(urllib.parse.parse_qsl(b)); a=q.get('Action',''); t=s.headers.get('X-Amz-Target','')
        m=re.search(r'Credential=[^/]+/\d+/([^/]+)/([^/]+)/',s.headers.get('Authorization','')); reg,svc=(m.group(1),m.group(2)) if m else ('us-east-1','')
        r=None
        if a=='GetCallerIdentity': r=x('<GetCallerIdentityResponse xmlns="https://sts.amazonaws.com/doc/2011-06-15/"><GetCallerIdentityResult><Arn>arn:aws:iam::123456789012:user/test</Arn><UserId>AIDAEXAMPLE</UserId><Account>123456789012</Account></GetCallerIdentityResult></GetCallerIdentityResponse>')
        elif a=='DescribeAvailabilityZones':
            i=''.join(f'<item><zoneName>{reg}{c}</zoneName><zoneId>x1-az{k}</zoneId><zoneState>available</zoneState><regionName>{reg}</regionName><optInStatus>opt-in-not-required</optInStatus><groupName>{reg}</groupName><zoneType>availability-zone</zoneType></item>' for k,c in enumerate('abc',1))
            r=x(f'<DescribeAvailabilityZonesResponse xmlns="http://ec2.amazonaws.com/doc/2016-11-15/"><requestId>1</requestId><availabilityZoneInfo>{i}</availabilityZoneInfo></DescribeAvailabilityZonesResponse>')
        elif a=='DescribeVpcEndpointServices': 
            sv=q.get('Filter.1.Value.1') or q.get('ServiceName.1') or 'com.amazonaws.'+reg+'.s3'
            r=x(f'<DescribeVpcEndpointServicesResponse xmlns="http://ec2.amazonaws.com/doc/2016-11-15/"><requestId>1</requestId><serviceNameSet><item>{sv}</item></serviceNameSet><serviceDetailSet><item><serviceName>{sv}</serviceName><serviceId>vpce-svc-1</serviceId><serviceType><item><serviceType>Gateway</serviceType></item></serviceType><availabilityZoneSet><item>{reg}a</item></availabilityZoneSet><owner>amazon</owner><acceptanceRequired>false</acceptanceRequired></item></serviceDetailSet></DescribeVpcEndpointServicesResponse>')
        elif a=='DescribeImages':
            r=x('<DescribeImagesResponse xmlns="http://ec2.amazonaws.com/doc/2016-11-15/"><requestId>1</requestId><imagesSet><item><imageId>ami-0123456789abcdef0</imageId><name>al2023-ami-x</name><creationDate>2026-01-01T00:00:00.000Z</creationDate><imageState>available</imageState><architecture>x86_64</architecture><rootDeviceType>ebs</rootDeviceType><rootDeviceName>/dev/xvda</rootDeviceName><virtualizationType>hvm</virtualizationType><hypervisor>xen</hypervisor><isPublic>true</isPublic><imageOwnerId>137112412989</imageOwnerId></item></imagesSet></DescribeImagesResponse>')
        elif t.endswith('ValidateStateMachineDefinition'): r=200,'application/x-amz-json-1.0',json.dumps({'result':'OK','diagnostics':[]})
        elif t.endswith('GetParameter'):
            nm=json.loads(b)['Name']; v='ami-0123456789abcdef0' if 'image_id' in nm or 'ami' in nm else 'value'
            if 'recommended' in nm and not nm.endswith('image_id'): v=json.dumps({'image_id':'ami-0123456789abcdef0'})
            r=200,'application/x-amz-json-1.1',json.dumps({'Parameter':{'Name':nm,'Type':'String','Value':v,'Version':1,'ARN':'arn:aws:ssm:'+reg+'::parameter'+nm,'DataType':'text'}})
        elif s.path.startswith('/2013-04-01/hostedzone'):
            z='<HostedZone><Id>/hostedzone/Z0123456789ABC</Id><Name>terraform-aws-modules.modules.tf.</Name><CallerReference>x</CallerReference><Config><PrivateZone>false</PrivateZone></Config><ResourceRecordSetCount>2</ResourceRecordSetCount></HostedZone>'
            h='<?xml version="1.0"?>'
            if s.path.split('?')[0].rstrip('/').endswith('hostedzone'): r=x(h+f'<ListHostedZonesResponse xmlns="https://route53.amazonaws.com/doc/2013-04-01/"><HostedZones>{z}</HostedZones><IsTruncated>false</IsTruncated><MaxItems>100</MaxItems></ListHostedZonesResponse>')
            else: r=x(h+f'<GetHostedZoneResponse xmlns="https://route53.amazonaws.com/doc/2013-04-01/">{z}<DelegationSet><NameServers><NameServer>ns-1.awsdns-01.com</NameServer></NameServers></DelegationSet></GetHostedZoneResponse>')
        elif s.path.startswith('/2013-04-01/tags/'): r=x('<?xml version="1.0"?><ListTagsForResourceResponse xmlns="https://route53.amazonaws.com/doc/2013-04-01/"><ResourceTagSet><ResourceType>hostedzone</ResourceType><ResourceId>Z0123456789ABC</ResourceId><Tags></Tags></ResourceTagSet></ListTagsForResourceResponse>')
        elif svc=='s3' and s.path.split('?')[0]=='/': r=x('<?xml version="1.0"?><ListAllMyBucketsResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Owner><ID>'+'a'*64+'</ID><DisplayName>t</DisplayName></Owner><Buckets></Buckets></ListAllMyBucketsResult>')
        if r is None:
            r=(400,'text/xml','<ErrorResponse><Error><Type>Sender</Type><Code>NotImplementedByFake</Code><Message>fake</Message></Error><RequestId>1</RequestId></ErrorResponse>')
        d=r[2].encode(); s.send_response(r[0]); s.send_header('Content-Type',r[1]); s.send_header('Content-Length',str(len(d))); s.end_headers(); s.wfile.write(d)
http.server.ThreadingHTTPServer(('127.0.0.1',int(sys.argv[1])),H).serve_forever()
