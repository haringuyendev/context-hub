namespace HIS.Core.EntityFramework.Entity.M02
{
    public class M02_Prescription
    {
        public long PrescriptionID { get; set; }
        public long PatientID { get; set; }
        public DateTime CreatedAt { get; set; }
        public string? Frequency { get; set; }
    }
}
