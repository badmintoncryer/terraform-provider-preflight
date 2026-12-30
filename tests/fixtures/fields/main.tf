# Fields that need each other, or shut each other out. Only the text of the AWS documentation says so, and terraform plan takes them all.
# AWS turned down the settings of each resource named bad (2026-12-30, through CloudFormation). Nothing is wrong with the ones named good
terraform {
  required_providers { aws = { source = "hashicorp/aws", version = ">= 6.0" } }
}
provider "aws" {
  region                      = "us-east-1"
  access_key                  = "fake"
  secret_key                  = "fake"
  skip_credentials_validation = true
  skip_requesting_account_id  = true
  skip_metadata_api_check     = true
}
locals {
  arn     = "arn:aws:iam::123456789012:role/example"
  subnets = ["subnet-0123456789abcdef0", "subnet-0123456789abcdef1"]
}

resource "aws_autoscalingplans_scaling_plan" "bad" {
  name = "bad"
  application_source { cloudformation_stack_arn = "arn:aws:cloudformation:us-east-1:123456789012:stack/a/b" }
  # No load metric to forecast from
  scaling_instruction {
    max_capacity                             = 2
    min_capacity                             = 1
    resource_id                              = "autoScalingGroup/a"
    scalable_dimension                       = "autoscaling:autoScalingGroup:DesiredCapacity"
    service_namespace                        = "autoscaling"
    predictive_scaling_mode                  = "ForecastOnly"
    predictive_scaling_max_capacity_behavior = "SetMaxCapacityAboveForecastCapacity"
    target_tracking_configuration {
      predefined_scaling_metric_specification { predefined_scaling_metric_type = "ASGAverageCPUUtilization" }
      target_value = 50
    }
  }
}
resource "aws_autoscalingplans_scaling_plan" "good" {
  name = "good"
  application_source { cloudformation_stack_arn = "arn:aws:cloudformation:us-east-1:123456789012:stack/a/b" }
  scaling_instruction {
    max_capacity                             = 2
    min_capacity                             = 1
    resource_id                              = "autoScalingGroup/a"
    scalable_dimension                       = "autoscaling:autoScalingGroup:DesiredCapacity"
    service_namespace                        = "autoscaling"
    predictive_scaling_mode                  = "ForecastOnly"
    predictive_scaling_max_capacity_behavior = "SetMaxCapacityAboveForecastCapacity"
    predictive_scaling_max_capacity_buffer   = 10
    predefined_load_metric_specification { predefined_load_metric_type = "ASGTotalCPUUtilization" }
    target_tracking_configuration {
      predefined_scaling_metric_specification { predefined_scaling_metric_type = "ASGAverageCPUUtilization" }
      target_value = 50
    }
  }
}

resource "aws_ce_anomaly_monitor" "bad" {
  name         = "bad"
  monitor_type = "DIMENSIONAL"
}
resource "aws_ce_anomaly_monitor" "good" {
  name              = "good"
  monitor_type      = "DIMENSIONAL"
  monitor_dimension = "SERVICE"
}
resource "aws_ce_anomaly_monitor" "good_custom" {
  name                  = "good"
  monitor_type          = "CUSTOM"
  monitor_specification = jsonencode({ Tags = { Key = "Team", Values = ["a"] } })
}
resource "aws_ce_anomaly_subscription" "bad" {
  name             = "bad"
  frequency        = "DAILY"
  monitor_arn_list = [aws_ce_anomaly_monitor.good.arn]
  subscriber {
    type    = "EMAIL"
    address = "a@example.com"
  }
}
resource "aws_ce_anomaly_subscription" "good" {
  name             = "good"
  frequency        = "DAILY"
  monitor_arn_list = [aws_ce_anomaly_monitor.good.arn]
  subscriber {
    type    = "EMAIL"
    address = "a@example.com"
  }
  threshold_expression {
    dimension {
      key           = "ANOMALY_TOTAL_IMPACT_ABSOLUTE"
      match_options = ["GREATER_THAN_OR_EQUAL"]
      values        = ["100"]
    }
  }
}

resource "aws_cloudwatch_metric_alarm" "bad" {
  alarm_name = "bad"
  evaluation_criteria {
    promql_criteria { query = "up == 0" }
  }
}
resource "aws_cloudwatch_metric_alarm" "good" {
  alarm_name          = "good"
  evaluation_interval = 60
  evaluation_criteria {
    promql_criteria { query = "up == 0" }
  }
}
resource "aws_cloudwatch_metric_alarm" "good_metric" {
  alarm_name          = "good"
  comparison_operator = "GreaterThanThreshold"
  evaluation_periods  = 1
  metric_name         = "CPUUtilization"
  namespace           = "AWS/EC2"
  period              = 60
  statistic           = "Average"
  threshold           = 1
}

resource "aws_cloudwatch_log_transformer" "bad" {
  log_group_arn = "arn:aws:logs:us-east-1:123456789012:log-group:a"
  transformer_config {
    parse_json {}
  }
  transformer_config {
    list_to_map {
      source  = "a"
      key     = "k"
      flatten = true
    }
  }
}
resource "aws_cloudwatch_log_transformer" "good" {
  log_group_arn = "arn:aws:logs:us-east-1:123456789012:log-group:a"
  transformer_config {
    parse_json {}
  }
  transformer_config {
    list_to_map {
      source            = "a"
      key               = "k"
      flatten           = true
      flattened_element = "first"
    }
  }
}

resource "aws_codebuild_fleet" "bad" {
  name             = "bad"
  base_capacity    = 1
  compute_type     = "ATTRIBUTE_BASED_COMPUTE"
  environment_type = "LINUX_CONTAINER"
}
resource "aws_codebuild_fleet" "good" {
  name             = "good"
  base_capacity    = 1
  compute_type     = "ATTRIBUTE_BASED_COMPUTE"
  environment_type = "LINUX_CONTAINER"
  compute_configuration {
    vcpu   = 2
    memory = 4
  }
}
resource "aws_codebuild_project" "bad" {
  name         = "bad"
  service_role = local.arn
  artifacts { type = "NO_ARTIFACTS" }
  environment {
    compute_type = "ATTRIBUTE_BASED_COMPUTE"
    image        = "aws/codebuild/amazonlinux-x86_64-standard:5.0"
    type         = "LINUX_CONTAINER"
  }
  source {
    type      = "NO_SOURCE"
    buildspec = "version: 0.2"
  }
}
resource "aws_codebuild_project" "good" {
  name         = "good"
  service_role = local.arn
  artifacts { type = "NO_ARTIFACTS" }
  environment {
    compute_type = "ATTRIBUTE_BASED_COMPUTE"
    image        = "aws/codebuild/amazonlinux-x86_64-standard:5.0"
    type         = "LINUX_CONTAINER"
    fleet { fleet_arn = aws_codebuild_fleet.good.arn }
  }
  source {
    type      = "NO_SOURCE"
    buildspec = "version: 0.2"
  }
}

resource "aws_datasync_task" "bad" {
  source_location_arn      = "arn:aws:datasync:us-east-1:123456789012:location/loc-0123456789abcdef0"
  destination_location_arn = "arn:aws:datasync:us-east-1:123456789012:location/loc-0123456789abcdef1"
  options { atime = "NONE" } # mtime is PRESERVE by default
}
resource "aws_datasync_task" "good" {
  source_location_arn      = "arn:aws:datasync:us-east-1:123456789012:location/loc-0123456789abcdef0"
  destination_location_arn = "arn:aws:datasync:us-east-1:123456789012:location/loc-0123456789abcdef1"
  options {
    atime = "NONE"
    mtime = "NONE"
  }
}

resource "aws_dms_s3_endpoint" "bad" {
  endpoint_id             = "bad"
  endpoint_type           = "target"
  bucket_name             = "example"
  service_access_role_arn = local.arn
  cdc_inserts_only        = true
  cdc_inserts_and_updates = true
}
resource "aws_dms_s3_endpoint" "good" {
  endpoint_id             = "good"
  endpoint_type           = "target"
  bucket_name             = "example"
  service_access_role_arn = local.arn
  cdc_inserts_only        = true
}

resource "aws_launch_template" "bad" {
  name = "bad"
  network_interfaces {
    ipv4_prefixes     = ["10.0.0.16/28"]
    ipv4_prefix_count = 1
  }
}
resource "aws_launch_template" "good" {
  name = "good"
  network_interfaces {
    ipv4_prefixes     = ["10.0.0.16/28"]
    ipv6_prefix_count = 1
  }
}
resource "aws_ec2_fleet" "bad" {
  type = "maintain"
  launch_template_config {
    launch_template_specification {
      launch_template_id = aws_launch_template.good.id
      version            = "1"
    }
  }
  spot_options {
    maintenance_strategies {
      capacity_rebalance { replacement_strategy = "launch-before-terminate" }
    }
  }
  target_capacity_specification {
    default_target_capacity_type = "spot"
    total_target_capacity        = 0
  }
}
# The plan shows instance_pools_to_use_count = 1, which the provider does not send with capacity-optimized
resource "aws_ec2_fleet" "good" {
  type = "maintain"
  launch_template_config {
    launch_template_specification {
      launch_template_id = aws_launch_template.good.id
      version            = "1"
    }
  }
  spot_options {
    allocation_strategy = "capacity-optimized"
    maintenance_strategies {
      capacity_rebalance {
        replacement_strategy = "launch-before-terminate"
        termination_delay    = 120
      }
    }
  }
  target_capacity_specification {
    default_target_capacity_type = "spot"
    total_target_capacity        = 0
  }
}
resource "aws_spot_fleet_request" "bad" {
  iam_fleet_role              = local.arn
  target_capacity             = 1
  allocation_strategy         = "capacityOptimized"
  instance_pools_to_use_count = 2
  launch_specification {
    instance_type = "t3.micro"
    ami           = "ami-0123456789abcdef0"
  }
}
resource "aws_spot_fleet_request" "bad_type" {
  iam_fleet_role  = local.arn
  target_capacity = 1
  fleet_type      = "request"
  launch_specification {
    instance_type = "t3.micro"
    ami           = "ami-0123456789abcdef0"
  }
  spot_maintenance_strategies {
    capacity_rebalance { replacement_strategy = "launch" }
  }
}
resource "aws_spot_fleet_request" "good" {
  iam_fleet_role      = local.arn
  target_capacity     = 1
  allocation_strategy = "capacityOptimized"
  launch_specification {
    instance_type = "t3.micro"
    ami           = "ami-0123456789abcdef0"
  }
}

resource "aws_vpc_route_server" "bad" {
  amazon_side_asn = 65000
  persist_routes  = "enable"
}
resource "aws_vpc_route_server" "good" {
  amazon_side_asn         = 65000
  persist_routes          = "enable"
  persist_routes_duration = 1
}
resource "aws_vpc_ipv6_cidr_block_association" "bad" {
  vpc_id          = "vpc-0123456789abcdef0"
  ipv6_cidr_block = "2600:1f18:1234:5600::/56"
}
resource "aws_vpc_ipv6_cidr_block_association" "good" {
  vpc_id          = "vpc-0123456789abcdef0"
  ipv6_cidr_block = "2600:1f18:1234:5600::/56"
  ipv6_pool       = "ipv6pool-ec2-0123456789abcdef0"
}
resource "aws_vpc_ipv6_cidr_block_association" "good_generated" {
  vpc_id                           = "vpc-0123456789abcdef0"
  assign_generated_ipv6_cidr_block = true
}

resource "aws_ecs_service" "bad" {
  name            = "bad"
  task_definition = "a:1"
  volume_configuration {
    name = "v"
    managed_ebs_volume {
      role_arn                   = local.arn
      size_in_gb                 = 10
      volume_initialization_rate = 100
    }
  }
}
# canary_configuration does not go with LINEAR, but then the provider does not send it
resource "aws_ecs_service" "good" {
  name            = "good"
  task_definition = "a:1"
  deployment_configuration {
    strategy = "LINEAR"
    linear_configuration {
      step_percent              = 10
      step_bake_time_in_minutes = 1
    }
    canary_configuration {
      canary_percent              = 10
      canary_bake_time_in_minutes = 1
    }
  }
  volume_configuration {
    name = "v"
    managed_ebs_volume {
      role_arn                   = local.arn
      snapshot_id                = "snap-0123456789abcdef0"
      volume_initialization_rate = 100
    }
  }
}

resource "aws_elasticache_replication_group" "bad" {
  replication_group_id       = "bad"
  description                = "bad"
  node_type                  = "cache.t4g.micro"
  automatic_failover_enabled = true
  node_group_configuration {
    primary_availability_zone  = "us-east-1a"
    replica_availability_zones = ["us-east-1b"]
    replica_count              = 2
  }
}
resource "aws_elasticache_replication_group" "good" {
  replication_group_id       = "good"
  description                = "good"
  node_type                  = "cache.t4g.micro"
  automatic_failover_enabled = true
  node_group_configuration {
    primary_availability_zone  = "us-east-1a"
    replica_availability_zones = ["us-east-1b", "us-east-1c"]
    replica_count              = 2
  }
}

resource "aws_lb_listener_rule" "bad" {
  listener_arn = "arn:aws:elasticloadbalancing:us-east-1:123456789012:listener/app/a/0123456789abcdef/0123456789abcdef"
  action {
    type             = "forward"
    target_group_arn = "arn:aws:elasticloadbalancing:us-east-1:123456789012:targetgroup/a/0123456789abcdef"
  }
  condition {
    path_pattern { values = ["/a"] }
  }
  transform { type = "url-rewrite" }
}
resource "aws_lb_listener_rule" "good" {
  listener_arn = "arn:aws:elasticloadbalancing:us-east-1:123456789012:listener/app/a/0123456789abcdef/0123456789abcdef"
  action {
    type             = "forward"
    target_group_arn = "arn:aws:elasticloadbalancing:us-east-1:123456789012:targetgroup/a/0123456789abcdef"
  }
  condition {
    path_pattern { values = ["/a"] }
  }
  transform {
    type = "url-rewrite"
    url_rewrite_config {
      rewrite {
        regex   = "^/a"
        replace = "/b"
      }
    }
  }
}

resource "aws_fis_experiment_template" "bad" {
  description = "bad"
  role_arn    = local.arn
  action {
    name      = "wait"
    action_id = "aws:fis:wait"
    parameter {
      key   = "duration"
      value = "PT1M"
    }
  }
  stop_condition { source = "aws:cloudwatch:alarm" }
}
resource "aws_fis_experiment_template" "good" {
  description = "good"
  role_arn    = local.arn
  action {
    name      = "wait"
    action_id = "aws:fis:wait"
    parameter {
      key   = "duration"
      value = "PT1M"
    }
  }
  stop_condition {
    source = "aws:cloudwatch:alarm"
    value  = aws_cloudwatch_metric_alarm.good.arn
  }
}

resource "aws_fsx_openzfs_file_system" "bad" {
  deployment_type     = "MULTI_AZ_1"
  storage_type        = "INTELLIGENT_TIERING"
  subnet_ids          = local.subnets
  preferred_subnet_id = local.subnets[0]
  throughput_capacity = 1280
  read_cache_configuration { sizing_mode = "USER_PROVISIONED" }
}
resource "aws_fsx_openzfs_file_system" "good" {
  deployment_type     = "MULTI_AZ_1"
  storage_type        = "INTELLIGENT_TIERING"
  subnet_ids          = local.subnets
  preferred_subnet_id = local.subnets[0]
  throughput_capacity = 1280
  read_cache_configuration {
    sizing_mode = "USER_PROVISIONED"
    size        = 128
  }
}

resource "aws_imagebuilder_infrastructure_configuration" "bad" {
  name                  = "bad"
  instance_profile_name = "a"
  subnet_id             = local.subnets[0]
}
resource "aws_imagebuilder_infrastructure_configuration" "good" {
  name                  = "good"
  instance_profile_name = "a"
  subnet_id             = local.subnets[0]
  security_group_ids    = ["sg-0123456789abcdef0"]
}
resource "aws_imagebuilder_image_pipeline" "bad" {
  name                             = "bad"
  image_recipe_arn                 = "arn:aws:imagebuilder:us-east-1:123456789012:image-recipe/a/1.0.0"
  infrastructure_configuration_arn = aws_imagebuilder_infrastructure_configuration.good.arn
  workflow { workflow_arn = "arn:aws:imagebuilder:us-east-1:aws:workflow/build/build-image/1.0.0/1" }
}
resource "aws_imagebuilder_image_pipeline" "good" {
  name                             = "good"
  image_recipe_arn                 = "arn:aws:imagebuilder:us-east-1:123456789012:image-recipe/a/1.0.0"
  infrastructure_configuration_arn = aws_imagebuilder_infrastructure_configuration.good.arn
  execution_role                   = local.arn
  workflow { workflow_arn = "arn:aws:imagebuilder:us-east-1:aws:workflow/build/build-image/1.0.0/1" }
}
resource "aws_imagebuilder_image_pipeline" "good_default" {
  name                             = "good"
  image_recipe_arn                 = "arn:aws:imagebuilder:us-east-1:123456789012:image-recipe/a/1.0.0"
  infrastructure_configuration_arn = aws_imagebuilder_infrastructure_configuration.good.arn
}

resource "aws_ivs_recording_configuration" "bad" {
  destination_configuration {
    s3 { bucket_name = "example" }
  }
  thumbnail_configuration { recording_mode = "INTERVAL" }
}
resource "aws_ivs_recording_configuration" "good" {
  destination_configuration {
    s3 { bucket_name = "example" }
  }
  thumbnail_configuration {
    recording_mode          = "INTERVAL"
    target_interval_seconds = 30
  }
}

resource "aws_lakeformation_data_cells_filter" "good" {
  table_data {
    database_name    = "a"
    name             = "good"
    table_catalog_id = "123456789012"
    table_name       = "a"
    column_wildcard {}
    row_filter {
      all_rows_wildcard {}
    }
  }
}
resource "aws_lakeformation_data_cells_filter" "good_names" {
  table_data {
    database_name    = "a"
    name             = "good"
    table_catalog_id = "123456789012"
    table_name       = "a"
    column_names     = ["a"]
    row_filter { filter_expression = "a = 1" }
  }
}

resource "aws_rds_global_cluster" "bad" {
  global_cluster_identifier    = "bad"
  source_db_cluster_identifier = "arn:aws:rds:us-east-1:123456789012:cluster:a"
  storage_encrypted            = true
  force_destroy                = true
}
# The provider sends neither of the last two here
resource "aws_rds_global_cluster" "good" {
  global_cluster_identifier    = "good"
  source_db_cluster_identifier = "arn:aws:rds:us-east-1:123456789012:cluster:a"
  force_destroy                = true
  engine_version               = "8.0.mysql_aurora.3.08.0"
  storage_encrypted            = false
}

resource "aws_resourcegroups_group" "bad" {
  name = "bad"
  resource_query {
    query = jsonencode({ ResourceTypeFilters = ["AWS::AllSupported"], TagFilters = [{ Key = "a", Values = ["b"] }] })
  }
  configuration { type = "AWS::ResourceGroups::Generic" }
}
resource "aws_resourcegroups_group" "bad_query" {
  name = "bad"
  resource_query {
    type  = "TAG_FILTERS_1_0"
    query = jsonencode({ ResourceTypeFilters = ["AWS::AllSupported"], StackIdentifier = "arn:aws:cloudformation:us-east-1:123456789012:stack/a/b" })
  }
}
resource "aws_resourcegroups_group" "good" {
  name = "good"
  resource_query {
    query = jsonencode({ ResourceTypeFilters = ["AWS::AllSupported"], TagFilters = [{ Key = "a", Values = ["b"] }] })
  }
}

resource "aws_rolesanywhere_trust_anchor" "bad" {
  name = "bad"
  source {
    source_type = "AWS_ACM_PCA"
    source_data { acm_pca_arn = "arn:aws:acm-pca:us-east-1:123456789012:certificate-authority/a" }
  }
  notification_settings {
    enabled = true
    event   = "CA_CERTIFICATE_EXPIRY"
  }
}
resource "aws_rolesanywhere_trust_anchor" "good" {
  name = "good"
  source {
    source_type = "AWS_ACM_PCA"
    source_data { acm_pca_arn = "arn:aws:acm-pca:us-east-1:123456789012:certificate-authority/a" }
  }
  notification_settings {
    enabled   = true
    event     = "CA_CERTIFICATE_EXPIRY"
    threshold = 30
  }
}

resource "aws_s3vectors_vector_bucket" "bad" {
  vector_bucket_name = "bad"
  encryption_configuration { sse_type = "aws:kms" }
}
resource "aws_s3vectors_vector_bucket" "good" {
  vector_bucket_name = "good"
  encryption_configuration { sse_type = "AES256" }
}
