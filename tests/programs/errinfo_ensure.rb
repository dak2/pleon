def ee_body
  raise IndexError, "boom"
ensure
  ee_seen
end

def ee_seen
  e = $!
  puts e.nil? ? "ensure: nil" : "ensure: #{e.message}"
end

begin
  ee_body
rescue IndexError => e
  puts "rescued #{e.message}"
end
ee_seen

begin
  puts "plain"
ensure
  ee_seen
end
