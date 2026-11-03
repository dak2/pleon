class FmBad < StandardError
  def message
    raise "oops"
  end
end

begin
  FmBad.new.full_message
rescue => e
  puts e.class
  puts e.message
end
