class LfGauge
  attr_reader :rate

  def show
    puts "start"
    puts @rate
  end
end

LfGauge.new.show
