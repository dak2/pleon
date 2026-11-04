begin
  exit 3
rescue => err
  puts "bare rescue: #{err.message}"
rescue SystemExit => e
  puts e.status
  puts e.success?
  puts e.message
end

begin
  exit
rescue SystemExit => e
  puts e.status
  puts e.success?
end

begin
  exit false
rescue SystemExit => e
  puts e.status
end

begin
  begin
    exit 2
  ensure
    puts "ensure ran"
  end
rescue SystemExit
  puts "caught"
end

s = SystemExit.new
puts s.status
puts s.success?
puts s.message
puts SystemExit.new("bye").message

begin
  puts "leaving"
  exit 3
ensure
  puts "last ensure"
end
