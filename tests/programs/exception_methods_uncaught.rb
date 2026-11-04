class EmNotFound < StandardError
  def initialize(key)
    @key = key
    super("missing")
  end

  def message
    "no such key: #{@key} (#{super})"
  end
end

class EmLabel < StandardError
  def to_s
    "label " + super
  end
end

begin
  raise EmNotFound.new("a")
rescue => e
  puts e.message
  puts e.to_s
  puts "#{e.class}: #{e.message}"
end

begin
  raise EmLabel, "ignored"
rescue => e
  puts e.message
end

e = RuntimeError.new("plain")
puts e.message
puts e.to_s
puts e.backtrace.nil?
puts e.message.length
puts StandardError.new.message

begin
  raise ArgumentError, "first"
rescue => err
  begin
    raise err, "second"
  rescue => again
    puts again.message
    puts err.message
    puts again.class
  end
end

def em_fail
  raise "deep"
end

begin
  em_fail
rescue => e
  bt = e.backtrace
  puts bt.size if bt
  puts e.full_message(highlight: false)
end

raise EmNotFound.new("z")
